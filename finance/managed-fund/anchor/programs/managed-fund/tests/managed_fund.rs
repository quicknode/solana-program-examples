use {
    anchor_lang::{
        solana_program::{instruction::AccountMeta, instruction::Instruction},
        system_program, AccountDeserialize, Address, InstructionData, ToAccountMetas,
    },
    anchor_spl::token::spl_token,
    anchor_v2_testing::{litesvm::LiteSVM, Keypair, Signer},
    solana_account::Account as SolanaAccount,
    // LiteSVM's get_sysvar / set_sysvar want the host-side Clock, not pinocchio's.
    solana_clock::Clock,
    solana_kite::{
        create_associated_token_account, create_token_mint, create_wallet,
        get_token_account_balance, mint_tokens_to_token_account,
        send_transaction_from_instructions,
    },
};

use managed_fund::error::FundError;
use mock_swap_router::error::RouterError;

fn token_program_id() -> Address {
    "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA"
        .parse()
        .unwrap()
}

fn ata_program_id() -> Address {
    "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL"
        .parse()
        .unwrap()
}

fn pyth_receiver_program_id() -> Address {
    "rec5EKMGg6MxZYaMdyBfgwp4d5rB9T1VQH5pJv5LtFJ"
        .parse()
        .unwrap()
}

fn derive_ata(wallet: &Address, mint: &Address) -> Address {
    let (ata, _bump) = Address::find_program_address(
        &[wallet.as_ref(), token_program_id().as_ref(), mint.as_ref()],
        &ata_program_id(),
    );
    ata
}

/// Mock PriceUpdateV2 layout (see pyth-solana-receiver-sdk): price i64 at 73,
/// conf u64 at 81, publish_time i64 at 93, posted_slot u64 at 125. Exponent -8.
fn build_mock_price_update_account(
    price: i64,
    confidence: u64,
    exponent: i32,
    publish_time: i64,
    posted_slot: u64,
) -> Vec<u8> {
    let discriminator: [u8; 8] = [34, 241, 35, 99, 157, 126, 244, 205];
    let mut data = Vec::with_capacity(133);
    data.extend_from_slice(&discriminator);
    data.extend_from_slice(&[0u8; 32]);
    data.push(1u8);
    data.extend_from_slice(&[0xEFu8; 32]);
    data.extend_from_slice(&price.to_le_bytes());
    data.extend_from_slice(&confidence.to_le_bytes());
    data.extend_from_slice(&exponent.to_le_bytes());
    data.extend_from_slice(&publish_time.to_le_bytes());
    data.extend_from_slice(&(publish_time - 1).to_le_bytes());
    data.extend_from_slice(&price.to_le_bytes());
    data.extend_from_slice(&120_000u64.to_le_bytes());
    data.extend_from_slice(&posted_slot.to_le_bytes());
    data
}

fn set_price_feed(svm: &mut LiteSVM, key: Address, price: i64) {
    set_price_feed_posted_at(svm, key, price, 1);
}

/// Write a Pyth feed as if Pyth posted it in `posted_slot`.
fn set_price_feed_posted_at(svm: &mut LiteSVM, key: Address, price: i64, posted_slot: u64) {
    write_price_feed(svm, key, price, PYTH_EXPONENT, posted_slot);
}

/// Write a Pyth feed with its own exponent: Pyth's US equity feeds use -5.
fn write_price_feed(svm: &mut LiteSVM, key: Address, price: i64, exponent: i32, posted_slot: u64) {
    write_price_feed_with_confidence(svm, key, price, DEFAULT_CONFIDENCE, exponent, posted_slot);
}

/// Write a Pyth feed with its own confidence interval, in the price's units.
fn write_price_feed_with_confidence(
    svm: &mut LiteSVM,
    key: Address,
    price: i64,
    confidence: u64,
    exponent: i32,
    posted_slot: u64,
) {
    let data =
        build_mock_price_update_account(price, confidence, exponent, PUBLISH_TIME, posted_slot);
    write_price_feed_account(svm, key, data);
}

/// Write a Pyth feed as a partially verified update, laid out as Pyth's
/// receiver writes one: `verification_level` is `Partial { num_signatures }`,
/// tag 0 at offset 40 then the signature count at 41, so every later field sits
/// one byte further along than in a fully verified update.
fn write_partially_verified_price_feed(
    svm: &mut LiteSVM,
    key: Address,
    price: i64,
    num_signatures: u8,
) {
    let mut data =
        build_mock_price_update_account(price, DEFAULT_CONFIDENCE, PYTH_EXPONENT, PUBLISH_TIME, 1);
    data[40] = 0;
    data.insert(41, num_signatures);
    write_price_feed_account(svm, key, data);
}

/// Store `data` as a Pyth price account at `key`, owned by the Pyth receiver.
fn write_price_feed_account(svm: &mut LiteSVM, key: Address, data: Vec<u8>) {
    let rent = svm.minimum_balance_for_rent_exemption(data.len());
    svm.set_account(
        key,
        SolanaAccount {
            lamports: rent,
            data,
            owner: pyth_receiver_program_id(),
            executable: false,
            rent_epoch: 0,
        },
    )
    .unwrap();
}

const PUBLISH_TIME: i64 = 1_700_000_000;
/// A tight confidence interval, $0.001 at exponent -8, far inside the 1% limit.
const DEFAULT_CONFIDENCE: u64 = 100_000;
const USDC_DECIMALS: u8 = 6;
/// TSLAx and NVDAx carry the eight decimals the real tokens have. The fund
/// reads each mint's decimals rather than assuming USDC's six, so every basket
/// amount below is in eight-decimal minor units while shares and USDC stay in
/// six.
const ASSET_DECIMALS: u8 = 8;
/// The exponent of Pyth's crypto USD feeds, which the test feeds use unless a
/// test writes its own.
const PYTH_EXPONENT: i32 = -8;
const SECONDS_PER_YEAR: i64 = 31_536_000;
const SECONDS_PER_DAY: i64 = 86_400;

const TSLA_PRICE: i64 = 25_000_000_000; // $250 at PYTH_EXPONENT
const NVDA_PRICE: i64 = 18_000_000_000; // $180 at PYTH_EXPONENT
const TSLA_RATE: u64 = 250_000_000; // router USDC minor units per whole token
const NVDA_RATE: u64 = 180_000_000;

const FEE_BPS: u16 = 100; // 1%
const SLIPPAGE_BPS: u16 = 100; // 1%
const REBALANCE_THRESHOLD_BPS: u16 = 200; // two percentage points
const FUND_INDEX: u64 = 0; // fund PDA seed: "fund" + 0
/// Shares a fund's first deposit counts in the supply and mints to nobody.
const LOCKED_SHARES: u64 = managed_fund::MINIMUM_SHARES;

struct TestContext {
    svm: LiteSVM,
    fund_program_id: Address,
    router_program_id: Address,
    manager: Keypair,
    payer: Keypair,
    usdc_mint: Address,
    tsla_mint: Address,
    nvda_mint: Address,
    fund_pda: Address,
    share_mint_pda: Address,
    registry_pda: Address,
    approved_tsla: Address,
    approved_nvda: Address,
    router_config_pda: Address,
    tsla_rate_pda: Address,
    nvda_rate_pda: Address,
    vault_usdc: Address,
    vault_tsla: Address,
    vault_nvda: Address,
    router_usdc_treasury: Address,
    price_feed_tsla: Address,
    price_feed_nvda: Address,
}

impl TestContext {
    fn asset_config(&self, index: u8) -> Address {
        Address::find_program_address(
            &[b"asset", self.fund_pda.as_ref(), &[index]],
            &self.fund_program_id,
        )
        .0
    }
}

/// The `ProgramData` account the loader keeps for a program.
fn program_data_address(program_id: &Address) -> Address {
    let loader: Address = "BPFLoaderUpgradeab1e11111111111111111111111"
        .parse()
        .unwrap();
    Address::find_program_address(&[program_id.as_ref()], &loader).0
}

/// LiteSVM deploys programs with no upgrade authority. This writes
/// `upgrade_authority` into the program's `ProgramData` account, as a real
/// deploy by that wallet would. The layout is a 4-byte tag, an 8-byte slot, a
/// 1-byte "has authority" flag, then the authority's address.
fn set_upgrade_authority(svm: &mut LiteSVM, program_id: &Address, upgrade_authority: &Address) {
    let program_data = program_data_address(program_id);
    let mut account = svm
        .get_account(&program_data)
        .expect("LiteSVM creates the ProgramData account");
    account.data[12] = 1;
    account.data[13..45].copy_from_slice(upgrade_authority.as_ref());
    svm.set_account(program_data, account).unwrap();
}

/// Mints, router (config + rates + treasury), Pyth feeds, a registry with TSLAx
/// and NVDAx approved, and all derived PDAs. Does not create the fund.
fn setup_full() -> TestContext {
    setup_with_tsla_decimals(ASSET_DECIMALS)
}

/// `setup_full`, with TSLAx minted at `tsla_decimals` instead of eight.
fn setup_with_tsla_decimals(tsla_decimals: u8) -> TestContext {
    let fund_program_id = managed_fund::id();
    let router_program_id = mock_swap_router::id();

    let mut svm = anchor_v2_testing::svm();
    svm.add_program(
        fund_program_id,
        include_bytes!("../../../target/deploy/managed_fund.so"),
    )
    .unwrap();
    // Use std::fs::read() instead of include_bytes!() for the router program because
    // include_bytes!() runs at compile time, and during `anchor build` the IDL generation
    // step compiles tests before the .so files exist. Since this is a cross-program
    // dependency (not our own program), mock_swap_router.so may not be built yet at compile time.
    let router_bytes = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../target/deploy/mock_swap_router.so"
    ))
    .expect("mock_swap_router.so not found - run `anchor build` first");
    svm.add_program(router_program_id, &router_bytes).unwrap();

    svm.set_sysvar(&Clock {
        slot: 1,
        epoch_start_timestamp: PUBLISH_TIME,
        epoch: 0,
        leader_schedule_epoch: 0,
        unix_timestamp: PUBLISH_TIME,
    });

    // `payer` deployed the router, so it is the router's upgrade authority
    // and the only wallet that can create the router config.
    let payer = create_wallet(&mut svm, 100_000_000_000).unwrap();
    set_upgrade_authority(&mut svm, &router_program_id, &payer.pubkey());
    let manager = create_wallet(&mut svm, 10_000_000_000).unwrap();

    let usdc_mint = create_token_mint(&mut svm, &payer, USDC_DECIMALS, None, None).unwrap();
    let tsla_mint = create_token_mint(&mut svm, &payer, tsla_decimals, None, None).unwrap();
    let nvda_mint = create_token_mint(&mut svm, &payer, ASSET_DECIMALS, None, None).unwrap();

    let (router_config_pda, _) =
        Address::find_program_address(&[b"router_config"], &router_program_id);

    // The router mints basket assets on swap, so its config account, which signs
    // the router's token CPIs, must hold their mint authority.
    for basket_mint in [&tsla_mint, &nvda_mint] {
        let ix = spl_token::instruction::set_authority(
            &spl_token::ID,
            basket_mint,
            Some(&router_config_pda),
            spl_token::instruction::AuthorityType::MintTokens,
            &payer.pubkey(),
            &[],
        )
        .unwrap();
        send_transaction_from_instructions(&mut svm, vec![ix], &[&payer], &payer.pubkey(), None)
            .unwrap();
    }

    let (fund_pda, _) = Address::find_program_address(
        &[b"fund", FUND_INDEX.to_le_bytes().as_ref()],
        &fund_program_id,
    );
    let (share_mint_pda, _) =
        Address::find_program_address(&[b"share_mint", fund_pda.as_ref()], &fund_program_id);
    let (registry_pda, _) =
        Address::find_program_address(&[b"registry", payer.pubkey().as_ref()], &fund_program_id);
    let (approved_tsla, _) = Address::find_program_address(
        &[b"approved_asset", registry_pda.as_ref(), tsla_mint.as_ref()],
        &fund_program_id,
    );
    let (approved_nvda, _) = Address::find_program_address(
        &[b"approved_asset", registry_pda.as_ref(), nvda_mint.as_ref()],
        &fund_program_id,
    );
    let (tsla_rate_pda, _) =
        Address::find_program_address(&[b"rate", tsla_mint.as_ref()], &router_program_id);
    let (nvda_rate_pda, _) =
        Address::find_program_address(&[b"rate", nvda_mint.as_ref()], &router_program_id);

    let vault_usdc = derive_ata(&fund_pda, &usdc_mint);
    let vault_tsla = derive_ata(&fund_pda, &tsla_mint);
    let vault_nvda = derive_ata(&fund_pda, &nvda_mint);
    let router_usdc_treasury = derive_ata(&router_config_pda, &usdc_mint);

    let price_feed_tsla = Keypair::new().pubkey();
    let price_feed_nvda = Keypair::new().pubkey();
    set_price_feed(&mut svm, price_feed_tsla, TSLA_PRICE);
    set_price_feed(&mut svm, price_feed_nvda, NVDA_PRICE);

    // Router: init, rates, treasury.
    let init_router_ix = Instruction::new_with_bytes(
        router_program_id,
        &mock_swap_router::instruction::InitializeRouter { usdc_mint }.data(),
        mock_swap_router::accounts::InitializeRouterAccountConstraints {
            authority: payer.pubkey(),
            usdc_mint,
            router_config: router_config_pda,
            program_data: program_data_address(&router_program_id),
            token_program: token_program_id(),
            system_program: system_program::ID,
        }
        .to_account_metas(None),
    );
    send_transaction_from_instructions(
        &mut svm,
        vec![init_router_ix],
        &[&payer],
        &payer.pubkey(),
        None,
    )
    .unwrap();

    for (mint, rate, rate_pda) in [
        (tsla_mint, TSLA_RATE, tsla_rate_pda),
        (nvda_mint, NVDA_RATE, nvda_rate_pda),
    ] {
        let ix = Instruction::new_with_bytes(
            router_program_id,
            &mock_swap_router::instruction::SetRate {
                mint,
                usdc_per_token: rate,
            }
            .data(),
            mock_swap_router::accounts::SetRateAccountConstraints {
                authority: payer.pubkey(),
                router_config: router_config_pda,
                asset_mint: mint,
                usdc_mint,
                asset_rate: rate_pda,
                router_usdc_treasury,
                associated_token_program: ata_program_id(),
                token_program: token_program_id(),
                system_program: system_program::ID,
            }
            .to_account_metas(None),
        );
        send_transaction_from_instructions(&mut svm, vec![ix], &[&payer], &payer.pubkey(), None)
            .unwrap();
    }

    mint_tokens_to_token_account(
        &mut svm,
        &usdc_mint,
        &router_usdc_treasury,
        10_000_000_000u64,
        &payer,
        None,
    )
    .unwrap();

    // Registry with both basket assets approved, bound to their feeds.
    let init_registry_ix = Instruction::new_with_bytes(
        fund_program_id,
        &managed_fund::instruction::InitializeRegistry {}.data(),
        managed_fund::accounts::InitializeRegistryAccountConstraints {
            authority: payer.pubkey(),
            registry: registry_pda,
            system_program: system_program::ID,
        }
        .to_account_metas(None),
    );
    send_transaction_from_instructions(
        &mut svm,
        vec![init_registry_ix],
        &[&payer],
        &payer.pubkey(),
        None,
    )
    .unwrap();

    for (mint, feed, entry) in [
        (tsla_mint, price_feed_tsla, approved_tsla),
        (nvda_mint, price_feed_nvda, approved_nvda),
    ] {
        let ix = Instruction::new_with_bytes(
            fund_program_id,
            &managed_fund::instruction::ApproveAsset { price_feed: feed }.data(),
            managed_fund::accounts::ApproveAssetAccountConstraints {
                authority: payer.pubkey(),
                registry: registry_pda,
                asset_mint: mint,
                approved_asset: entry,
                system_program: system_program::ID,
            }
            .to_account_metas(None),
        );
        send_transaction_from_instructions(&mut svm, vec![ix], &[&payer], &payer.pubkey(), None)
            .unwrap();
    }

    TestContext {
        svm,
        fund_program_id,
        router_program_id,
        manager,
        payer,
        usdc_mint,
        tsla_mint,
        nvda_mint,
        fund_pda,
        share_mint_pda,
        registry_pda,
        approved_tsla,
        approved_nvda,
        router_config_pda,
        tsla_rate_pda,
        nvda_rate_pda,
        vault_usdc,
        vault_tsla,
        vault_nvda,
        router_usdc_treasury,
        price_feed_tsla,
        price_feed_nvda,
    }
}

fn initialize_fund_instruction(
    ctx: &TestContext,
    fee_bps: u16,
    max_slippage_bps: u16,
    rebalance_threshold_bps: u16,
    router: Address,
) -> Instruction {
    Instruction::new_with_bytes(
        ctx.fund_program_id,
        &managed_fund::instruction::InitializeFund {
            index: FUND_INDEX,
            fee_bps,
            max_slippage_bps,
            rebalance_threshold_bps,
            swap_router: router,
        }
        .data(),
        managed_fund::accounts::InitializeFundAccountConstraints {
            manager: ctx.manager.pubkey(),
            usdc_mint: ctx.usdc_mint,
            registry: ctx.registry_pda,
            fund: ctx.fund_pda,
            share_mint: ctx.share_mint_pda,
            vault_usdc: ctx.vault_usdc,
            associated_token_program: ata_program_id(),
            token_program: token_program_id(),
            system_program: system_program::ID,
        }
        .to_account_metas(None),
    )
}

fn init_fund(ctx: &mut TestContext, fee_bps: u16, slippage_bps: u16, router: Address) {
    let ix =
        initialize_fund_instruction(ctx, fee_bps, slippage_bps, REBALANCE_THRESHOLD_BPS, router);
    send_transaction_from_instructions(
        &mut ctx.svm,
        vec![ix],
        &[&ctx.manager],
        &ctx.manager.pubkey(),
        None,
    )
    .unwrap();
}

fn add_asset(
    ctx: &mut TestContext,
    index: u8,
    mint: Address,
    approved_asset: Address,
    vault: Address,
    weight_bps: u16,
) -> Result<(), solana_kite::SolanaKiteError> {
    let asset_config = ctx.asset_config(index);
    let ix = Instruction::new_with_bytes(
        ctx.fund_program_id,
        &managed_fund::instruction::AddAsset { weight_bps }.data(),
        managed_fund::accounts::AddAssetAccountConstraints {
            manager: ctx.manager.pubkey(),
            fund: ctx.fund_pda,
            registry: ctx.registry_pda,
            asset_mint: mint,
            approved_asset,
            asset_config,
            vault_asset: vault,
            associated_token_program: ata_program_id(),
            token_program: token_program_id(),
            system_program: system_program::ID,
        }
        .to_account_metas(None),
    );
    send_transaction_from_instructions(
        &mut ctx.svm,
        vec![ix],
        &[&ctx.manager],
        &ctx.manager.pubkey(),
        None,
    )
}

/// init fund + add TSLAx (index 0, 40%) + NVDAx (index 1, 60%).
fn standard_fund(ctx: &mut TestContext) {
    let router = ctx.router_program_id;
    init_fund(ctx, FEE_BPS, SLIPPAGE_BPS, router);
    let (tm, wt, vt) = (ctx.tsla_mint, ctx.approved_tsla, ctx.vault_tsla);
    add_asset(ctx, 0, tm, wt, vt, 4000).unwrap();
    let (nm, wn, vn) = (ctx.nvda_mint, ctx.approved_nvda, ctx.vault_nvda);
    add_asset(ctx, 1, nm, wn, vn, 6000).unwrap();
}

/// One asset's deposit remaining_accounts, in the order the handler reads:
/// [asset_config, vault, mint, rate, price_feed]. Deposit deploys into the asset,
/// so vault and mint must be writable.
fn asset_deposit_metas(
    config: Address,
    vault: Address,
    mint: Address,
    rate: Address,
    feed: Address,
) -> Vec<AccountMeta> {
    vec![
        AccountMeta::new_readonly(config, false),
        AccountMeta::new(vault, false),
        AccountMeta::new(mint, false),
        AccountMeta::new_readonly(rate, false),
        AccountMeta::new_readonly(feed, false),
    ]
}

fn deposit_remaining_tsla(ctx: &TestContext) -> Vec<AccountMeta> {
    asset_deposit_metas(
        ctx.asset_config(0),
        ctx.vault_tsla,
        ctx.tsla_mint,
        ctx.tsla_rate_pda,
        ctx.price_feed_tsla,
    )
}

/// remaining_accounts for a deposit into the two-asset standard fund.
fn deposit_remaining(ctx: &TestContext) -> Vec<AccountMeta> {
    let mut metas = deposit_remaining_tsla(ctx);
    metas.extend(asset_deposit_metas(
        ctx.asset_config(1),
        ctx.vault_nvda,
        ctx.nvda_mint,
        ctx.nvda_rate_pda,
        ctx.price_feed_nvda,
    ));
    metas
}

/// Named accounts for a deposit (everything except per-asset remaining_accounts).
fn deposit_named_metas(ctx: &TestContext, user: &Keypair) -> Vec<AccountMeta> {
    managed_fund::accounts::DepositAccountConstraints {
        depositor: user.pubkey(),
        fund: ctx.fund_pda,
        share_mint: ctx.share_mint_pda,
        usdc_mint: ctx.usdc_mint,
        depositor_usdc_account: derive_ata(&user.pubkey(), &ctx.usdc_mint),
        depositor_share_account: derive_ata(&user.pubkey(), &ctx.share_mint_pda),
        vault_usdc: ctx.vault_usdc,
        router_config: ctx.router_config_pda,
        router_usdc_treasury: ctx.router_usdc_treasury,
        swap_router_program: ctx.router_program_id,
        associated_token_program: ata_program_id(),
        token_program: token_program_id(),
        system_program: system_program::ID,
    }
    .to_account_metas(None)
}

fn deposit_instruction(
    ctx: &TestContext,
    user: &Keypair,
    usdc_amount: u64,
    minimum_shares: u64,
    remaining: Vec<AccountMeta>,
) -> Instruction {
    let mut metas = deposit_named_metas(ctx, user);
    metas.extend(remaining);
    Instruction::new_with_bytes(
        ctx.fund_program_id,
        &managed_fund::instruction::Deposit {
            usdc_amount,
            minimum_shares,
        }
        .data(),
        metas,
    )
}

/// Deposit into the two-asset standard fund, auto-deploying at the target weights.
fn do_deposit(
    ctx: &mut TestContext,
    user: &Keypair,
    usdc_amount: u64,
    minimum_shares: u64,
) -> Address {
    let remaining = deposit_remaining(ctx);
    let ix = deposit_instruction(ctx, user, usdc_amount, minimum_shares, remaining);
    send_transaction_from_instructions(&mut ctx.svm, vec![ix], &[user], &user.pubkey(), None)
        .unwrap();
    derive_ata(&user.pubkey(), &ctx.share_mint_pda)
}

/// Deposit into a TSLAx-only fund.
fn do_deposit_tsla_only(
    ctx: &mut TestContext,
    user: &Keypair,
    usdc_amount: u64,
    minimum_shares: u64,
) -> Address {
    let remaining = deposit_remaining_tsla(ctx);
    let ix = deposit_instruction(ctx, user, usdc_amount, minimum_shares, remaining);
    send_transaction_from_instructions(&mut ctx.svm, vec![ix], &[user], &user.pubkey(), None)
        .unwrap();
    derive_ata(&user.pubkey(), &ctx.share_mint_pda)
}

/// Update the router's exchange rate for a mint (and its Pyth feed stays the caller's
/// job). Used to keep the router quote in step with a price move.
fn set_router_rate(ctx: &mut TestContext, mint: Address, rate: u64, rate_pda: Address) {
    let ix = Instruction::new_with_bytes(
        ctx.router_program_id,
        &mock_swap_router::instruction::SetRate {
            mint,
            usdc_per_token: rate,
        }
        .data(),
        mock_swap_router::accounts::SetRateAccountConstraints {
            authority: ctx.payer.pubkey(),
            router_config: ctx.router_config_pda,
            asset_mint: mint,
            usdc_mint: ctx.usdc_mint,
            asset_rate: rate_pda,
            router_usdc_treasury: ctx.router_usdc_treasury,
            associated_token_program: ata_program_id(),
            token_program: token_program_id(),
            system_program: system_program::ID,
        }
        .to_account_metas(None),
    );
    send_transaction_from_instructions(
        &mut ctx.svm,
        vec![ix],
        &[&ctx.payer],
        &ctx.payer.pubkey(),
        None,
    )
    .unwrap();
}

/// Move NVDAx's price: rewrite its Pyth feed and update the router rate to match.
fn set_nvda_price(ctx: &mut TestContext, price: i64, rate: u64) {
    set_price_feed(&mut ctx.svm, ctx.price_feed_nvda, price);
    let nvda_mint = ctx.nvda_mint;
    let nvda_rate_pda = ctx.nvda_rate_pda;
    set_router_rate(ctx, nvda_mint, rate, nvda_rate_pda);
}

fn set_weight(
    ctx: &mut TestContext,
    index: u8,
    weight_bps: u16,
) -> Result<(), solana_kite::SolanaKiteError> {
    let ix = Instruction::new_with_bytes(
        ctx.fund_program_id,
        &managed_fund::instruction::SetWeight { weight_bps }.data(),
        managed_fund::accounts::SetWeightAccountConstraints {
            manager: ctx.manager.pubkey(),
            fund: ctx.fund_pda,
            asset_config: ctx.asset_config(index),
        }
        .to_account_metas(None),
    );
    send_transaction_from_instructions(
        &mut ctx.svm,
        vec![ix],
        &[&ctx.manager],
        &ctx.manager.pubkey(),
        None,
    )
}

/// init fund + add only TSLAx at 40%, so total weight is 4000: the fund is
/// under-allocated and rejects deposits until its weights reach 100%.
fn tsla_only_fund(ctx: &mut TestContext) {
    let router = ctx.router_program_id;
    init_fund(ctx, FEE_BPS, SLIPPAGE_BPS, router);
    let (tm, wt, vt) = (ctx.tsla_mint, ctx.approved_tsla, ctx.vault_tsla);
    add_asset(ctx, 0, tm, wt, vt, 4000).unwrap();
}

fn read_fund(ctx: &TestContext) -> managed_fund::state::Fund {
    let account = ctx.svm.get_account(&ctx.fund_pda).unwrap();
    managed_fund::state::Fund::try_deserialize(&mut &account.data[..]).unwrap()
}

/// How a failed transaction reports one of the program's errors: Anchor numbers
/// them from 6000 in declaration order.
fn program_error(error: FundError) -> String {
    format!("Custom({})", 6000 + error as u32)
}

/// How a failed transaction reports one of the mock router's errors, raised
/// inside the swap CPI: numbered from 6000 like the fund's own.
fn router_error(error: RouterError) -> String {
    format!("Custom({})", 6000 + error as u32)
}

/// How a failed transaction reports one of Anchor's own errors: a constraint
/// error is its code, numbered from 2000, as a custom program error.
fn anchor_error(error: anchor_lang::ErrorCode) -> String {
    format!("{:?}", anchor_lang::prelude::ProgramError::from(error))
}

/// Recorded holdings must equal the vaults' token balances whenever nothing has
/// been donated: a mismatch means a handler moved tokens without recording it.
fn assert_holdings_match_vaults(ctx: &TestContext) {
    let fund = read_fund(ctx);
    assert_eq!(
        fund.usdc_holdings,
        get_token_account_balance(&ctx.svm, &ctx.vault_usdc).unwrap(),
        "recorded USDC matches the USDC vault"
    );
    assert_eq!(
        fund.asset_holdings[0],
        get_token_account_balance(&ctx.svm, &ctx.vault_tsla).unwrap(),
        "recorded TSLAx matches the TSLAx vault"
    );
    assert_eq!(
        fund.asset_holdings[1],
        get_token_account_balance(&ctx.svm, &ctx.vault_nvda).unwrap(),
        "recorded NVDAx matches the NVDAx vault"
    );
}

/// Transfer USDC straight into the fund's USDC vault with an ordinary token
/// transfer, never calling the deposit handler.
fn donate_usdc(ctx: &mut TestContext, donor: &Keypair, amount: u64) {
    let ix = spl_token::instruction::transfer(
        &spl_token::ID,
        &derive_ata(&donor.pubkey(), &ctx.usdc_mint),
        &ctx.vault_usdc,
        &donor.pubkey(),
        &[],
        amount,
    )
    .unwrap();
    send_transaction_from_instructions(&mut ctx.svm, vec![ix], &[donor], &donor.pubkey(), None)
        .unwrap();
}

/// A holder's position valued in USDC minor units at the test's starting prices
/// (TSLAx $250, NVDAx $180), floored. An asset balance is in eight-decimal
/// minor units and its price is at `PYTH_EXPONENT`, so the product is scaled by
/// `10^(USDC_DECIMALS + PYTH_EXPONENT - ASSET_DECIMALS)` to reach USDC minor
/// units, as the program's `asset_value_in_usdc` does.
fn value_in_usdc(ctx: &TestContext, owner: &Address) -> u64 {
    let balance = |mint: &Address| {
        get_token_account_balance(&ctx.svm, &derive_ata(owner, mint)).unwrap_or(0) as u128
    };
    let scale = 10u128.pow((ASSET_DECIMALS as i32 - PYTH_EXPONENT - USDC_DECIMALS as i32) as u32);
    let in_usdc = |amount: u128, price: i64| amount * price as u128 / scale;
    (balance(&ctx.usdc_mint)
        + in_usdc(balance(&ctx.tsla_mint), TSLA_PRICE)
        + in_usdc(balance(&ctx.nvda_mint), NVDA_PRICE)) as u64
}

fn read_asset_config(ctx: &TestContext, index: u8) -> managed_fund::state::AssetConfig {
    let account = ctx.svm.get_account(&ctx.asset_config(index)).unwrap();
    managed_fund::state::AssetConfig::try_deserialize(&mut &account.data[..]).unwrap()
}

/// A rebalance of the standard fund, signed by `caller`: the program computes
/// the trade, so the caller names only the pair. The remaining accounts are the
/// same five per asset that a deposit takes.
fn rebalance_instruction(
    ctx: &TestContext,
    caller: &Keypair,
    sell_index: u8,
    buy_index: u8,
) -> Instruction {
    rebalance_instruction_with(ctx, caller, sell_index, buy_index, deposit_remaining(ctx))
}

fn rebalance_instruction_with(
    ctx: &TestContext,
    caller: &Keypair,
    sell_index: u8,
    buy_index: u8,
    remaining: Vec<AccountMeta>,
) -> Instruction {
    let mut metas = managed_fund::accounts::RebalanceAccountConstraints {
        caller: caller.pubkey(),
        fund: ctx.fund_pda,
        usdc_mint: ctx.usdc_mint,
        vault_usdc: ctx.vault_usdc,
        router_config: ctx.router_config_pda,
        router_usdc_treasury: ctx.router_usdc_treasury,
        swap_router_program: ctx.router_program_id,
        associated_token_program: ata_program_id(),
        token_program: token_program_id(),
        system_program: system_program::ID,
    }
    .to_account_metas(None);
    metas.extend(remaining);
    Instruction::new_with_bytes(
        ctx.fund_program_id,
        &managed_fund::instruction::Rebalance {
            sell_index,
            buy_index,
        }
        .data(),
        metas,
    )
}

/// Rebalance the standard fund, signed by a fresh wallet that is neither the
/// manager nor a depositor.
fn try_rebalance(
    ctx: &mut TestContext,
    sell_index: u8,
    buy_index: u8,
) -> Result<(), solana_kite::SolanaKiteError> {
    let stranger = create_wallet(&mut ctx.svm, 1_000_000_000).unwrap();
    let ix = rebalance_instruction(ctx, &stranger, sell_index, buy_index);
    send_transaction_from_instructions(
        &mut ctx.svm,
        vec![ix],
        &[&stranger],
        &stranger.pubkey(),
        None,
    )
}

fn do_rebalance(ctx: &mut TestContext, sell_index: u8, buy_index: u8) {
    try_rebalance(ctx, sell_index, buy_index).unwrap();
}

/// Assert that a transaction failed, and that it reported `expected`, the
/// `Custom(code)` the error is sent as.
fn assert_failed_with(result: Result<(), solana_kite::SolanaKiteError>, expected: &str, why: &str) {
    let err = format!("{:?}", result.expect_err(why));
    assert!(
        err.contains(expected),
        "{why}: expected {expected}, got {err}"
    );
}

/// Assert that a transaction failed with one of the program's errors.
fn assert_program_error(
    result: Result<(), solana_kite::SolanaKiteError>,
    error: FundError,
    why: &str,
) {
    assert_failed_with(result, &program_error(error), why);
}

/// Assert that a transaction failed with one of the mock router's errors.
fn assert_router_error(
    result: Result<(), solana_kite::SolanaKiteError>,
    error: RouterError,
    why: &str,
) {
    assert_failed_with(result, &router_error(error), why);
}

/// Assert that a transaction failed on one of Anchor's own account constraints.
fn assert_anchor_error(
    result: Result<(), solana_kite::SolanaKiteError>,
    error: anchor_lang::ErrorCode,
    why: &str,
) {
    assert_failed_with(result, &anchor_error(error), why);
}

/// Move the clock `seconds` past the test's starting time, `PUBLISH_TIME`.
fn advance_seconds(ctx: &mut TestContext, seconds: i64) {
    let clock = ctx.svm.get_sysvar::<Clock>();
    ctx.svm.set_sysvar(&Clock {
        slot: clock.slot + 1_000_000,
        epoch_start_timestamp: clock.epoch_start_timestamp,
        epoch: clock.epoch,
        leader_schedule_epoch: clock.leader_schedule_epoch,
        unix_timestamp: PUBLISH_TIME + seconds,
    });
}

fn advance_one_year(ctx: &mut TestContext) {
    advance_seconds(ctx, SECONDS_PER_YEAR);
}

fn do_collect_fees(ctx: &mut TestContext) -> Address {
    let manager_share = derive_ata(&ctx.manager.pubkey(), &ctx.share_mint_pda);
    let ix = Instruction::new_with_bytes(
        ctx.fund_program_id,
        &managed_fund::instruction::CollectFees {}.data(),
        managed_fund::accounts::CollectFeesAccountConstraints {
            manager: ctx.manager.pubkey(),
            fund: ctx.fund_pda,
            share_mint: ctx.share_mint_pda,
            manager_share_account: manager_share,
            payer: ctx.payer.pubkey(),
            associated_token_program: ata_program_id(),
            token_program: token_program_id(),
            system_program: system_program::ID,
        }
        .to_account_metas(None),
    );
    send_transaction_from_instructions(
        &mut ctx.svm,
        vec![ix],
        &[&ctx.payer],
        &ctx.payer.pubkey(),
        None,
    )
    .unwrap();
    manager_share
}

fn fund_user(ctx: &mut TestContext, usdc_amount: u64) -> Keypair {
    let user = create_wallet(&mut ctx.svm, 10_000_000_000).unwrap();
    let user_usdc = create_associated_token_account(
        &mut ctx.svm,
        &user.pubkey(),
        &ctx.usdc_mint,
        &ctx.payer,
        None,
    )
    .unwrap();
    mint_tokens_to_token_account(
        &mut ctx.svm,
        &ctx.usdc_mint,
        &user_usdc,
        usdc_amount,
        &ctx.payer,
        None,
    )
    .unwrap();
    user
}

// ----------------------------------------------------------------------------

/// Maria deployed the mock router, so she is its upgrade authority. Before
/// she has created the router config, Mallory calls `initialize_router`. The
/// config can only be created once and its authority sets the rate every swap
/// trades at, so if the first caller could create it Mallory would set the
/// rates for good. Only the upgrade authority may create it.
#[test]
fn test_only_the_upgrade_authority_can_create_the_router() {
    let router_program_id = mock_swap_router::id();
    let mut svm = anchor_v2_testing::svm();
    let router_bytes = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../target/deploy/mock_swap_router.so"
    ))
    .expect("mock_swap_router.so not found - run `anchor build` first");
    svm.add_program(router_program_id, &router_bytes).unwrap();

    let maria = create_wallet(&mut svm, 100_000_000_000).unwrap();
    let mallory = create_wallet(&mut svm, 100_000_000_000).unwrap();
    set_upgrade_authority(&mut svm, &router_program_id, &maria.pubkey());
    let usdc_mint = create_token_mint(&mut svm, &maria, USDC_DECIMALS, None, None).unwrap();
    let (router_config_pda, _) =
        Address::find_program_address(&[b"router_config"], &router_program_id);

    let initialize_router_instruction = |authority: &Keypair| {
        Instruction::new_with_bytes(
            router_program_id,
            &mock_swap_router::instruction::InitializeRouter { usdc_mint }.data(),
            mock_swap_router::accounts::InitializeRouterAccountConstraints {
                authority: authority.pubkey(),
                usdc_mint,
                router_config: router_config_pda,
                program_data: program_data_address(&router_program_id),
                token_program: token_program_id(),
                system_program: system_program::ID,
            }
            .to_account_metas(None),
        )
    };

    let result = send_transaction_from_instructions(
        &mut svm,
        vec![initialize_router_instruction(&mallory)],
        &[&mallory],
        &mallory.pubkey(),
        None,
    );
    assert_router_error(
        result,
        RouterError::NotUpgradeAuthority,
        "Mallory is not the router's upgrade authority",
    );
    assert!(
        svm.get_account(&router_config_pda).is_none(),
        "Mallory created the router config"
    );

    // Maria creates the router config and is recorded as its authority. The
    // authority's address follows the 8-byte discriminator.
    send_transaction_from_instructions(
        &mut svm,
        vec![initialize_router_instruction(&maria)],
        &[&maria],
        &maria.pubkey(),
        None,
    )
    .expect("the upgrade authority creates the router config");
    let router_config = svm
        .get_account(&router_config_pda)
        .expect("router config exists");
    assert_eq!(&router_config.data[8..40], maria.pubkey().as_ref());
}

#[test]
fn test_initialize_and_add_assets() {
    let mut ctx = setup_full();
    standard_fund(&mut ctx);

    let account = ctx.svm.get_account(&ctx.fund_pda).unwrap();
    let fund = managed_fund::state::Fund::try_deserialize(&mut &account.data[..]).unwrap();
    assert_eq!(fund.asset_count, 2);
    assert_eq!(fund.total_weight_bps, 10_000);
    assert_eq!(fund.fee_bps, FEE_BPS);
    assert_eq!(fund.max_slippage_bps, SLIPPAGE_BPS);
    assert_eq!(fund.registry, ctx.registry_pda);

    let cfg0 = ctx.svm.get_account(&ctx.asset_config(0)).unwrap();
    let asset0 = managed_fund::state::AssetConfig::try_deserialize(&mut &cfg0.data[..]).unwrap();
    assert_eq!(asset0.mint, ctx.tsla_mint);
    assert_eq!(asset0.price_feed, ctx.price_feed_tsla);
    assert_eq!(asset0.vault, ctx.vault_tsla);
    assert_eq!(asset0.weight_bps, 4000);
}

#[test]
fn test_add_asset_rejects_unapproved() {
    let mut ctx = setup_full();
    let router = ctx.router_program_id;
    init_fund(&mut ctx, FEE_BPS, SLIPPAGE_BPS, router);

    // A mint that was never approved: its approved_asset PDA does not exist.
    let rogue_mint =
        create_token_mint(&mut ctx.svm, &ctx.payer, ASSET_DECIMALS, None, None).unwrap();
    let (rogue_entry, _) = Address::find_program_address(
        &[
            b"approved_asset",
            ctx.registry_pda.as_ref(),
            rogue_mint.as_ref(),
        ],
        &ctx.fund_program_id,
    );
    let rogue_vault = derive_ata(&ctx.fund_pda, &rogue_mint);

    let result = add_asset(&mut ctx, 0, rogue_mint, rogue_entry, rogue_vault, 5000);
    // The approved_asset PDA was never created, so Anchor finds an empty
    // system-owned account where it expects program data.
    assert_failed_with(
        result,
        &format!(
            "{:?}",
            anchor_lang::prelude::ProgramError::UninitializedAccount
        ),
        "adding an unapproved mint must fail",
    );
}

#[test]
fn test_add_asset_rejects_weight_overflow() {
    let mut ctx = setup_full();
    let router = ctx.router_program_id;
    init_fund(&mut ctx, FEE_BPS, SLIPPAGE_BPS, router);
    let (tm, wt, vt) = (ctx.tsla_mint, ctx.approved_tsla, ctx.vault_tsla);
    add_asset(&mut ctx, 0, tm, wt, vt, 6000).unwrap();
    let (nm, wn, vn) = (ctx.nvda_mint, ctx.approved_nvda, ctx.vault_nvda);
    let result = add_asset(&mut ctx, 1, nm, wn, vn, 6000);
    assert_program_error(
        result,
        FundError::WeightOverflow,
        "weights over 10000 bps must fail",
    );
}

/// Create a fresh mint and approve it in the registry. The bound price feed is an
/// arbitrary pubkey: callers that never value this asset (e.g. the cap boundary test)
/// do not need a real feed account.
fn create_and_approve_mint(ctx: &mut TestContext) -> (Address, Address) {
    let mint = create_token_mint(&mut ctx.svm, &ctx.payer, ASSET_DECIMALS, None, None).unwrap();
    let (entry, _) = Address::find_program_address(
        &[b"approved_asset", ctx.registry_pda.as_ref(), mint.as_ref()],
        &ctx.fund_program_id,
    );
    let ix = Instruction::new_with_bytes(
        ctx.fund_program_id,
        &managed_fund::instruction::ApproveAsset {
            price_feed: Keypair::new().pubkey(),
        }
        .data(),
        managed_fund::accounts::ApproveAssetAccountConstraints {
            authority: ctx.payer.pubkey(),
            registry: ctx.registry_pda,
            asset_mint: mint,
            approved_asset: entry,
            system_program: system_program::ID,
        }
        .to_account_metas(None),
    );
    send_transaction_from_instructions(
        &mut ctx.svm,
        vec![ix],
        &[&ctx.payer],
        &ctx.payer.pubkey(),
        None,
    )
    .unwrap();
    (mint, entry)
}

#[test]
fn test_add_asset_enforces_max_assets() {
    let mut ctx = setup_full();
    let router = ctx.router_program_id;
    init_fund(&mut ctx, FEE_BPS, SLIPPAGE_BPS, router);

    // Fill the basket to the cap: 16 assets at 625 bps each = 10000.
    for index in 0..16u8 {
        let (mint, entry) = create_and_approve_mint(&mut ctx);
        let vault = derive_ata(&ctx.fund_pda, &mint);
        add_asset(&mut ctx, index, mint, entry, vault, 625).unwrap();
    }
    let fund = read_fund(&ctx);
    assert_eq!(fund.asset_count, 16);
    assert_eq!(fund.total_weight_bps, 10_000);

    // The 17th asset must be rejected. Weight 0 so the cap, not the weight sum, trips.
    let (mint, entry) = create_and_approve_mint(&mut ctx);
    let vault = derive_ata(&ctx.fund_pda, &mint);
    let result = add_asset(&mut ctx, 16, mint, entry, vault, 0);
    assert_program_error(
        result,
        FundError::TooManyAssets,
        "adding beyond MAX_ASSETS must revert",
    );
}

#[test]
fn test_initialize_rejects_excessive_fee() {
    let mut ctx = setup_full();
    let excessive = managed_fund::instructions::initialize_fund::MAX_FEE_BPS + 1;
    let ix = Instruction::new_with_bytes(
        ctx.fund_program_id,
        &managed_fund::instruction::InitializeFund {
            index: FUND_INDEX,
            fee_bps: excessive,
            max_slippage_bps: SLIPPAGE_BPS,
            rebalance_threshold_bps: REBALANCE_THRESHOLD_BPS,
            swap_router: ctx.router_program_id,
        }
        .data(),
        managed_fund::accounts::InitializeFundAccountConstraints {
            manager: ctx.manager.pubkey(),
            usdc_mint: ctx.usdc_mint,
            registry: ctx.registry_pda,
            fund: ctx.fund_pda,
            share_mint: ctx.share_mint_pda,
            vault_usdc: ctx.vault_usdc,
            associated_token_program: ata_program_id(),
            token_program: token_program_id(),
            system_program: system_program::ID,
        }
        .to_account_metas(None),
    );
    let r = send_transaction_from_instructions(
        &mut ctx.svm,
        vec![ix],
        &[&ctx.manager],
        &ctx.manager.pubkey(),
        None,
    );
    assert_program_error(
        r,
        FundError::FeeTooHigh,
        "fee above MAX_FEE_BPS must be rejected",
    );
}

#[test]
fn test_initialize_rejects_excessive_slippage() {
    let mut ctx = setup_full();
    let excessive = managed_fund::instructions::initialize_fund::MAX_SLIPPAGE_BPS + 1;
    let ix = Instruction::new_with_bytes(
        ctx.fund_program_id,
        &managed_fund::instruction::InitializeFund {
            index: FUND_INDEX,
            fee_bps: FEE_BPS,
            max_slippage_bps: excessive,
            rebalance_threshold_bps: REBALANCE_THRESHOLD_BPS,
            swap_router: ctx.router_program_id,
        }
        .data(),
        managed_fund::accounts::InitializeFundAccountConstraints {
            manager: ctx.manager.pubkey(),
            usdc_mint: ctx.usdc_mint,
            registry: ctx.registry_pda,
            fund: ctx.fund_pda,
            share_mint: ctx.share_mint_pda,
            vault_usdc: ctx.vault_usdc,
            associated_token_program: ata_program_id(),
            token_program: token_program_id(),
            system_program: system_program::ID,
        }
        .to_account_metas(None),
    );
    let r = send_transaction_from_instructions(
        &mut ctx.svm,
        vec![ix],
        &[&ctx.manager],
        &ctx.manager.pubkey(),
        None,
    );
    assert_program_error(
        r,
        FundError::SlippageConfigTooHigh,
        "slippage above MAX_SLIPPAGE_BPS must be rejected",
    );
}

#[test]
fn test_deposit_first() {
    let mut ctx = setup_full();
    standard_fund(&mut ctx);

    let amount = 1_000_000u64; // 1 USDC
    let user = fund_user(&mut ctx, amount);
    let user_share = do_deposit(&mut ctx, &user, amount, amount - LOCKED_SHARES);

    // First deposit is priced 1:1: the supply is the whole deposit, of which
    // LOCKED_SHARES are minted to nobody. It is deployed at 40/60: 0.4 USDC -> TSLAx, 0.6 -> NVDAx,
    // leaving no idle USDC. The basket vaults count eight-decimal minor units.
    assert_eq!(
        get_token_account_balance(&ctx.svm, &user_share).unwrap(),
        amount - LOCKED_SHARES
    );
    assert_eq!(read_fund(&ctx).total_shares, amount);
    assert_eq!(
        get_token_account_balance(&ctx.svm, &ctx.vault_usdc).unwrap(),
        0
    );
    // 0.4 USDC / 250 = 0.0016 TSLAx; 0.6 USDC / 180 = 0.00333333 NVDAx (floor).
    assert_eq!(
        get_token_account_balance(&ctx.svm, &ctx.vault_tsla).unwrap(),
        160_000
    );
    assert_eq!(
        get_token_account_balance(&ctx.svm, &ctx.vault_nvda).unwrap(),
        333_333
    );
}

/// Deposit values each asset rounding up, so the NAV it prices shares against
/// is never understated. A 1 USDC first deposit leaves the fund holding 160,000
/// TSLAx minor units, worth exactly 400,000 USDC minor units, and 333,333
/// NVDAx minor units, worth 599,999.4. A second 1 USDC deposit buys the same
/// amounts, and the value it adds is floored per asset: 400,000 + 599,999 =
/// 999,999. Floored per asset the NAV would also be 999,999 and the deposit
/// would mint floor(999,999 * 1,000,000 / 999,999) = 1,000,000 shares, a full
/// share for 0.4 of a minor unit it did not add, taken from the first holder.
/// Rounded up the NAV is 1,000,000 and the deposit mints
/// floor(999,999 * 1,000,000 / 1,000,000) = 999,999.
#[test]
fn test_deposit_values_assets_rounding_up() {
    let mut ctx = setup_full();
    standard_fund(&mut ctx);

    let amount = 1_000_000u64; // 1 USDC
    let first = fund_user(&mut ctx, amount);
    do_deposit(&mut ctx, &first, amount, amount - LOCKED_SHARES);
    let fund = read_fund(&ctx);
    assert_eq!(fund.usdc_holdings, 0);
    assert_eq!(fund.asset_holdings[0], 160_000);
    assert_eq!(fund.asset_holdings[1], 333_333);
    assert_eq!(fund.total_shares, 1_000_000);

    let second = fund_user(&mut ctx, amount);
    let second_share = do_deposit(&mut ctx, &second, amount, 1);
    assert_eq!(
        get_token_account_balance(&ctx.svm, &second_share).unwrap(),
        999_999,
        "a NAV floored per asset would have minted 1,000,000 shares"
    );
    assert_eq!(read_fund(&ctx).total_shares, 1_999_999);
}

#[test]
fn test_deposit_rejects_underallocated() {
    let mut ctx = setup_full();
    // TSLAx at 40% only: total weight is 4000, so the fund is not investable yet.
    tsla_only_fund(&mut ctx);

    let user = fund_user(&mut ctx, 10_000_000);
    let ix = deposit_instruction(&ctx, &user, 10_000_000, 1, deposit_remaining_tsla(&ctx));
    let r =
        send_transaction_from_instructions(&mut ctx.svm, vec![ix], &[&user], &user.pubkey(), None);
    assert_program_error(
        r,
        FundError::FundNotFullyAllocated,
        "deposit into an under-allocated fund must revert",
    );

    // Bring TSLAx to 100%; the deposit now succeeds and deploys fully into TSLAx.
    // Fresh blockhash so the retry is not byte-identical to the reverted attempt.
    set_weight(&mut ctx, 0, 10_000).unwrap();
    ctx.svm.expire_blockhash();
    do_deposit_tsla_only(&mut ctx, &user, 10_000_000, 1);

    // 10 USDC / 250 = 0.04 TSLAx, with no idle USDC left.
    assert_eq!(
        get_token_account_balance(&ctx.svm, &ctx.vault_tsla).unwrap(),
        4_000_000
    );
    assert_eq!(
        get_token_account_balance(&ctx.svm, &ctx.vault_usdc).unwrap(),
        0
    );
}

#[test]
fn test_deposit_rejects_slippage() {
    let mut ctx = setup_full();
    standard_fund(&mut ctx);

    // Router rate for TSLAx far worse than the oracle: the deposit's TSLAx deploy
    // leg asks the router for at least the oracle amount less 1%, the router
    // refuses, and its error reverts the whole deposit.
    let (tsla_mint, tsla_rate_pda) = (ctx.tsla_mint, ctx.tsla_rate_pda);
    set_router_rate(&mut ctx, tsla_mint, 300_000_000, tsla_rate_pda);

    let user = fund_user(&mut ctx, 10_000_000);
    let ix = deposit_instruction(&ctx, &user, 10_000_000, 1, deposit_remaining(&ctx));
    let r =
        send_transaction_from_instructions(&mut ctx.svm, vec![ix], &[&user], &user.pubkey(), None);
    assert_router_error(
        r,
        RouterError::SlippageExceeded,
        "deposit deploy leg worse than oracle must revert the deposit",
    );
}

#[test]
fn test_deposit_rejects_unregistered_router() {
    let mut ctx = setup_full();
    // Register a different router than the deployed mock, then fully allocate 40/60.
    let bogus_router = Address::new_unique();
    init_fund(&mut ctx, FEE_BPS, SLIPPAGE_BPS, bogus_router);
    let (tm, wt, vt) = (ctx.tsla_mint, ctx.approved_tsla, ctx.vault_tsla);
    add_asset(&mut ctx, 0, tm, wt, vt, 4000).unwrap();
    let (nm, wn, vn) = (ctx.nvda_mint, ctx.approved_nvda, ctx.vault_nvda);
    add_asset(&mut ctx, 1, nm, wn, vn, 6000).unwrap();

    let user = fund_user(&mut ctx, 10_000_000);
    let ix = deposit_instruction(&ctx, &user, 10_000_000, 1, deposit_remaining(&ctx));
    let r =
        send_transaction_from_instructions(&mut ctx.svm, vec![ix], &[&user], &user.pubkey(), None);
    assert_program_error(
        r,
        FundError::InvalidSwapRouter,
        "deposit deploying through an unregistered router must fail",
    );
}

/// Simulate a cluster restart at `slot`: prices posted at or before it must be
/// rejected until Pyth posts again.
fn set_last_restart_slot(ctx: &mut TestContext, slot: u64) {
    ctx.svm
        .set_sysvar(&solana_sysvar::last_restart_slot::LastRestartSlot {
            last_restart_slot: slot,
        });
}

/// Under Alpenglow the Clock's unix_timestamp may only advance by up to twice
/// the slot time elapsed since the parent block, so after a halt it trails real
/// time and a price published just before the halt still passes the 60-second
/// staleness check. The fund must reject any price posted at or before the
/// restart slot until Pyth posts again.
#[test]
fn test_deposit_rejects_price_from_before_restart() {
    let mut ctx = setup_full();
    standard_fund(&mut ctx);
    let user = fund_user(&mut ctx, 10_000_000);

    // Both feeds were posted at slot 1. Simulate a halt: the cluster restarts
    // at slot 3, and the timestamp has barely moved, so the pre-halt prices are
    // still well inside the 60-second window and only the restart check can
    // catch them.
    let clock = ctx.svm.get_sysvar::<Clock>();
    ctx.svm.set_sysvar(&Clock {
        slot: 5,
        unix_timestamp: PUBLISH_TIME + 2,
        ..clock
    });
    set_last_restart_slot(&mut ctx, 3);

    let ix = deposit_instruction(&ctx, &user, 10_000_000, 1, deposit_remaining(&ctx));
    assert_program_error(
        send_transaction_from_instructions(&mut ctx.svm, vec![ix], &[&user], &user.pubkey(), None),
        FundError::PricePredatesRestart,
        "a deposit priced before the restart must fail",
    );

    // Pyth posting again after the restart reopens the fund. Fresh blockhash
    // so the retry is not byte-identical to the rejected deposit.
    set_price_feed_posted_at(&mut ctx.svm, ctx.price_feed_tsla, TSLA_PRICE, 4);
    set_price_feed_posted_at(&mut ctx.svm, ctx.price_feed_nvda, NVDA_PRICE, 4);
    ctx.svm.expire_blockhash();
    do_deposit(&mut ctx, &user, 10_000_000, 1);
    assert!(get_token_account_balance(&ctx.svm, &ctx.vault_tsla).unwrap() > 0);
}

#[test]
fn test_deposit_fair_pricing() {
    let mut ctx = setup_full();
    standard_fund(&mut ctx);

    // Alice deposits 900 USDC (first deposit 1:1 -> a supply of 900,000,000
    // shares, all hers but the locked minimum), auto-deployed
    // 40/60: 1.44 TSLAx + 3.0 NVDAx. NAV = 900 USDC.
    let alice = fund_user(&mut ctx, 900_000_000);
    let alice_share = do_deposit(&mut ctx, &alice, 900_000_000, 1);
    assert_eq!(
        get_token_account_balance(&ctx.svm, &alice_share).unwrap(),
        900_000_000 - LOCKED_SHARES
    );

    // NVDAx rises 180 -> 200. NAV rises to 0 + 1.44*250 + 3.0*200 = 960 USDC.
    set_nvda_price(&mut ctx, 20_000_000_000, 200_000_000);

    // Bob deposits 480 USDC at the higher NAV: shares = 480 * 900 / 960 = 450,000,000.
    // He pays today's price, so he does not dilute Alice's gain.
    let bob = fund_user(&mut ctx, 480_000_000);
    let bob_share = do_deposit(&mut ctx, &bob, 480_000_000, 1);
    assert_eq!(
        get_token_account_balance(&ctx.svm, &bob_share).unwrap(),
        450_000_000
    );

    // Alice's shares are untouched; supply is the two deposits combined.
    assert_eq!(
        get_token_account_balance(&ctx.svm, &alice_share).unwrap(),
        900_000_000 - LOCKED_SHARES
    );
    let fund = read_fund(&ctx);
    assert_eq!(fund.total_shares, 1_350_000_000);
}

/// A deposit's swaps can return less than the oracle price says, by up to the
/// fund's `max_slippage_bps`. Shares priced on the USDC the depositor sent
/// would give Bob shares for value the fund never received, and every holder
/// would share the loss. Shares are priced on what the swaps delivered, so the
/// loss is Bob's alone.
///
/// Alice deposits 900 USDC at router rates equal to the oracle prices: 1.44
/// TSLAx + 3.0 NVDAx, worth 900 USDC, and a supply of 900,000,000 shares. The
/// router's rates then move 1% above the oracle prices, inside the fund's 1%
/// slippage limit. Bob deposits 100 USDC:
///
/// - 40 USDC buys 0.15841584 TSLAx, worth 39.603960 USDC at the oracle's $250
/// - 60 USDC buys 0.33003300 NVDAx, worth 59.405940 USDC at the oracle's $180
///
/// The fund gained 99.009900 USDC of value, so Bob is minted 99,009,900
/// shares, not 100,000,000, and the shares that existed before his deposit are
/// still worth 900 USDC.
#[test]
fn test_deposit_prices_shares_on_value_received() {
    let mut ctx = setup_full();
    standard_fund(&mut ctx);

    let alice = fund_user(&mut ctx, 900_000_000);
    let alice_share = do_deposit(&mut ctx, &alice, 900_000_000, 1);
    let shares_before = read_fund(&ctx).total_shares;
    assert_eq!(shares_before, 900_000_000);

    // The router now charges 1% more than the oracle price for both assets.
    let (tsla_mint, tsla_rate_pda) = (ctx.tsla_mint, ctx.tsla_rate_pda);
    set_router_rate(&mut ctx, tsla_mint, 252_500_000, tsla_rate_pda);
    let (nvda_mint, nvda_rate_pda) = (ctx.nvda_mint, ctx.nvda_rate_pda);
    set_router_rate(&mut ctx, nvda_mint, 181_800_000, nvda_rate_pda);

    // Bob's `minimum_shares` is checked against the shares his deposit mints
    // after the swaps: asking for one share more than 99,009,900 is refused.
    let bob = fund_user(&mut ctx, 100_000_000);
    let instruction =
        deposit_instruction(&ctx, &bob, 100_000_000, 99_009_901, deposit_remaining(&ctx));
    let result = send_transaction_from_instructions(
        &mut ctx.svm,
        vec![instruction],
        &[&bob],
        &bob.pubkey(),
        None,
    );
    assert_program_error(
        result,
        FundError::SlippageTooHigh,
        "minimum_shares is checked against the shares minted after the swaps",
    );

    let bob_share = do_deposit(&mut ctx, &bob, 100_000_000, 99_009_900);
    assert_eq!(
        get_token_account_balance(&ctx.svm, &bob_share).unwrap(),
        99_009_900
    );
    assert_eq!(
        get_token_account_balance(&ctx.svm, &alice_share).unwrap(),
        900_000_000 - LOCKED_SHARES
    );

    // The fund's value at the oracle prices, floored: an eight-decimal asset
    // priced at `PYTH_EXPONENT` into six-decimal USDC.
    let fund = read_fund(&ctx);
    assert_eq!(fund.total_shares, 999_009_900);
    assert_eq!(fund.asset_holdings[0], 144_000_000 + 15_841_584);
    assert_eq!(fund.asset_holdings[1], 300_000_000 + 33_003_300);
    let scale = 10u128.pow((ASSET_DECIMALS as i32 - PYTH_EXPONENT - USDC_DECIMALS as i32) as u32);
    let net_asset_value = fund.usdc_holdings as u128
        + fund.asset_holdings[0] as u128 * TSLA_PRICE as u128 / scale
        + fund.asset_holdings[1] as u128 * NVDA_PRICE as u128 / scale;
    assert_eq!(net_asset_value, 999_009_900);

    // The 900,000,000 shares from before Bob's deposit are worth what they
    // were: 900 USDC. Bob's slippage did not reduce them.
    let value_of_earlier_shares =
        net_asset_value * shares_before as u128 / fund.total_shares as u128;
    assert_eq!(value_of_earlier_shares, 900_000_000);
    assert_holdings_match_vaults(&ctx);
}

#[test]
fn test_rebalance() {
    let mut ctx = setup_full();
    standard_fund(&mut ctx);

    // Alice deposits 900 USDC, auto-deployed to 1.44 TSLAx + 3.0 NVDAx (exactly 40/60).
    let alice = fund_user(&mut ctx, 900_000_000);
    do_deposit(&mut ctx, &alice, 900_000_000, 1);

    // NVDAx rises 180 -> 200, pushing the basket to 37.5 / 62.5 by value.
    set_nvda_price(&mut ctx, 20_000_000_000, 200_000_000);

    // A stranger, neither the manager nor a depositor, rebalances. The program
    // computes the trade back to 40/60: NVDAx is $24 over its $576 target and
    // TSLAx $24 under its $384 target, so it sells 0.12 NVDAx for 24 USDC and
    // buys 0.096 TSLAx with it.
    do_rebalance(&mut ctx, 1, 0);

    // 1.44 + 0.096 = 1.536 TSLAx; 3.0 - 0.12 = 2.88 NVDAx. Now 384 / 576 = 40 / 60.
    // The USDC vault nets to zero across the two legs.
    assert_eq!(
        get_token_account_balance(&ctx.svm, &ctx.vault_tsla).unwrap(),
        153_600_000
    );
    assert_eq!(
        get_token_account_balance(&ctx.svm, &ctx.vault_nvda).unwrap(),
        288_000_000
    );
    assert_eq!(
        get_token_account_balance(&ctx.svm, &ctx.vault_usdc).unwrap(),
        0
    );
}
/// Rebalance's sell floor rounds up, in the fund's favour. With NVDAx at
/// $200.00000001 the trade sells 11,999,999 NVDAx minor units, worth
/// 23,999,998.0012 USDC minor units, and the 1% tolerance keeps
/// 23,759,998.001188 of that, so the floor is 23,759,999. A router quoting
/// exactly 1% under $200 pays 23,759,998: a floor taken from the value floored
/// to 23,999,998 would be 23,759,998 and accept that sale, a fraction of a
/// minor unit short of the tolerance. Here it is refused, and a quote that pays
/// 23,759,999 goes through.
#[test]
fn test_rebalance_sell_floor_rounds_up() {
    let mut ctx = setup_full();
    standard_fund(&mut ctx);
    let alice = fund_user(&mut ctx, 900_000_000);
    do_deposit(&mut ctx, &alice, 900_000_000, 1);

    set_nvda_price(&mut ctx, 20_000_000_001, 198_000_000);
    assert_router_error(
        try_rebalance(&mut ctx, 1, 0),
        RouterError::SlippageExceeded,
        "a sale one minor unit under the rounded-up floor",
    );

    // 11,999,999 * 198,000,009 / 10^8 = 23,759,999.08, floored by the router.
    set_nvda_price(&mut ctx, 20_000_000_001, 198_000_009);
    do_rebalance(&mut ctx, 1, 0);

    // 23,759,999 USDC buys 9,503,999 TSLAx minor units at $250.
    let fund = read_fund(&ctx);
    assert_eq!(fund.asset_holdings[1], 300_000_000 - 11_999_999);
    assert_eq!(fund.asset_holdings[0], 144_000_000 + 9_503_999);
    assert_eq!(fund.usdc_holdings, 0);
    assert_holdings_match_vaults(&ctx);
}

#[test]
fn test_collect_fees() {
    let mut ctx = setup_full();
    standard_fund(&mut ctx);

    let user = fund_user(&mut ctx, 1_000_000_000); // 1000 USDC
    do_deposit(&mut ctx, &user, 1_000_000_000, 1);

    advance_one_year(&mut ctx);
    let manager_share = do_collect_fees(&mut ctx);

    // 1% of 1,000,000,000 = 10,000,000 fee shares, exactly.
    assert_eq!(
        get_token_account_balance(&ctx.svm, &manager_share).unwrap(),
        10_000_000
    );
    assert_eq!(read_fund(&ctx).total_shares, 1_010_000_000);
}

/// A fee that is not a whole number of shares rounds up, against the holders:
/// one day of a 1% fee on 1,000,000,000 shares is 27,397.26 shares, and the
/// manager is minted 27,398.
#[test]
fn test_collect_fees_rounds_up() {
    let mut ctx = setup_full();
    standard_fund(&mut ctx);

    let user = fund_user(&mut ctx, 1_000_000_000); // 1000 USDC
    do_deposit(&mut ctx, &user, 1_000_000_000, 1);

    advance_seconds(&mut ctx, SECONDS_PER_DAY);
    let manager_share = do_collect_fees(&mut ctx);

    assert_eq!(
        get_token_account_balance(&ctx.svm, &manager_share).unwrap(),
        27_398
    );
    assert_eq!(read_fund(&ctx).total_shares, 1_000_027_398);
}

fn withdraw_remaining(ctx: &TestContext, user: &Address) -> Vec<AccountMeta> {
    withdraw_remaining_to(
        ctx,
        derive_ata(user, &ctx.tsla_mint),
        derive_ata(user, &ctx.nvda_mint),
    )
}

/// A withdrawal's remaining accounts, in the order the handler reads:
/// [asset_config, vault, mint, recipient] per asset, paying TSLAx to
/// `tsla_recipient` and NVDAx to `nvda_recipient`.
fn withdraw_remaining_to(
    ctx: &TestContext,
    tsla_recipient: Address,
    nvda_recipient: Address,
) -> Vec<AccountMeta> {
    vec![
        AccountMeta::new_readonly(ctx.asset_config(0), false),
        AccountMeta::new(ctx.vault_tsla, false),
        AccountMeta::new_readonly(ctx.tsla_mint, false),
        AccountMeta::new(tsla_recipient, false),
        AccountMeta::new_readonly(ctx.asset_config(1), false),
        AccountMeta::new(ctx.vault_nvda, false),
        AccountMeta::new_readonly(ctx.nvda_mint, false),
        AccountMeta::new(nvda_recipient, false),
    ]
}

#[test]
fn test_withdraw() {
    let mut ctx = setup_full();
    standard_fund(&mut ctx);

    let user = fund_user(&mut ctx, 10_000_000);
    // Deposit auto-deploys 4 USDC -> 0.016 TSLAx and 6 USDC -> 0.03333333 NVDAx,
    // no idle USDC.
    let user_share = do_deposit(&mut ctx, &user, 10_000_000, 1);
    let shares = get_token_account_balance(&ctx.svm, &user_share).unwrap();

    // User needs token accounts for each asset paid in kind.
    let user_usdc = derive_ata(&user.pubkey(), &ctx.usdc_mint);
    create_associated_token_account(
        &mut ctx.svm,
        &user.pubkey(),
        &ctx.tsla_mint,
        &ctx.payer,
        None,
    )
    .unwrap();
    create_associated_token_account(
        &mut ctx.svm,
        &user.pubkey(),
        &ctx.nvda_mint,
        &ctx.payer,
        None,
    )
    .unwrap();

    let mut metas = managed_fund::accounts::WithdrawAccountConstraints {
        user: user.pubkey(),
        fund: ctx.fund_pda,
        share_mint: ctx.share_mint_pda,
        usdc_mint: ctx.usdc_mint,
        user_share_account: user_share,
        user_usdc_account: user_usdc,
        vault_usdc: ctx.vault_usdc,
        associated_token_program: ata_program_id(),
        token_program: token_program_id(),
        system_program: system_program::ID,
    }
    .to_account_metas(None);
    metas.extend(withdraw_remaining(&ctx, &user.pubkey()));

    let ix = Instruction::new_with_bytes(
        ctx.fund_program_id,
        &managed_fund::instruction::Withdraw {
            shares_to_burn: shares,
            min_usdc_out: 0,
        }
        .data(),
        metas,
    );
    send_transaction_from_instructions(&mut ctx.svm, vec![ix], &[&user], &user.pubkey(), None)
        .unwrap();

    // The sole holder withdraws every share they hold, in kind and with no
    // USDC: 9,999,000 of the 10,000,000 supply, so all but the locked shares'
    // 0.01% of the 0.016 TSLAx and 0.03333333 NVDAx, floored.
    assert_eq!(get_token_account_balance(&ctx.svm, &user_usdc).unwrap(), 0);
    assert_eq!(
        get_token_account_balance(&ctx.svm, &derive_ata(&user.pubkey(), &ctx.tsla_mint)).unwrap(),
        1_599_840
    );
    assert_eq!(
        get_token_account_balance(&ctx.svm, &derive_ata(&user.pubkey(), &ctx.nvda_mint)).unwrap(),
        3_332_999
    );
}

#[test]
fn test_withdraw_rejects_slippage() {
    let mut ctx = setup_full();
    standard_fund(&mut ctx);

    let user = fund_user(&mut ctx, 10_000_000);
    let user_share = do_deposit(&mut ctx, &user, 10_000_000, 1);
    let shares = get_token_account_balance(&ctx.svm, &user_share).unwrap();

    let user_usdc = derive_ata(&user.pubkey(), &ctx.usdc_mint);
    create_associated_token_account(
        &mut ctx.svm,
        &user.pubkey(),
        &ctx.tsla_mint,
        &ctx.payer,
        None,
    )
    .unwrap();
    create_associated_token_account(
        &mut ctx.svm,
        &user.pubkey(),
        &ctx.nvda_mint,
        &ctx.payer,
        None,
    )
    .unwrap();

    let mut metas = managed_fund::accounts::WithdrawAccountConstraints {
        user: user.pubkey(),
        fund: ctx.fund_pda,
        share_mint: ctx.share_mint_pda,
        usdc_mint: ctx.usdc_mint,
        user_share_account: user_share,
        user_usdc_account: user_usdc,
        vault_usdc: ctx.vault_usdc,
        associated_token_program: ata_program_id(),
        token_program: token_program_id(),
        system_program: system_program::ID,
    }
    .to_account_metas(None);
    metas.extend(withdraw_remaining(&ctx, &user.pubkey()));

    let ix = Instruction::new_with_bytes(
        ctx.fund_program_id,
        &managed_fund::instruction::Withdraw {
            shares_to_burn: shares,
            // The deposit was fully deployed, so the USDC payout is 0; demanding any
            // USDC back must revert.
            min_usdc_out: 1,
        }
        .data(),
        metas,
    );
    let r =
        send_transaction_from_instructions(&mut ctx.svm, vec![ix], &[&user], &user.pubkey(), None);
    assert_program_error(
        r,
        FundError::UsdcSlippage,
        "min_usdc_out above payout must revert",
    );
}

#[test]
fn test_deposit_rejects_incomplete_assets() {
    let mut ctx = setup_full();
    standard_fund(&mut ctx);

    let amount = 1_000_000u64;
    let user = fund_user(&mut ctx, amount);

    // Only one asset's accounts supplied (5) for a two-asset fund (needs 10).
    let ix = deposit_instruction(&ctx, &user, amount, 1, deposit_remaining_tsla(&ctx));
    let r =
        send_transaction_from_instructions(&mut ctx.svm, vec![ix], &[&user], &user.pubkey(), None);
    assert_program_error(
        r,
        FundError::IncompleteAssetAccounts,
        "incomplete asset accounts must revert",
    );
}

fn do_withdraw(ctx: &mut TestContext, user: &Keypair, shares: u64, min_usdc_out: u64) {
    create_associated_token_account(
        &mut ctx.svm,
        &user.pubkey(),
        &ctx.tsla_mint,
        &ctx.payer,
        None,
    )
    .unwrap();
    create_associated_token_account(
        &mut ctx.svm,
        &user.pubkey(),
        &ctx.nvda_mint,
        &ctx.payer,
        None,
    )
    .unwrap();
    let remaining = withdraw_remaining(ctx, &user.pubkey());
    let ix = withdraw_instruction(ctx, user, shares, min_usdc_out, remaining);
    send_transaction_from_instructions(&mut ctx.svm, vec![ix], &[user], &user.pubkey(), None)
        .unwrap();
}

/// A withdrawal of `shares` by `user`, paid in kind to the recipients named in
/// `remaining`.
fn withdraw_instruction(
    ctx: &TestContext,
    user: &Keypair,
    shares: u64,
    min_usdc_out: u64,
    remaining: Vec<AccountMeta>,
) -> Instruction {
    let mut metas = managed_fund::accounts::WithdrawAccountConstraints {
        user: user.pubkey(),
        fund: ctx.fund_pda,
        share_mint: ctx.share_mint_pda,
        usdc_mint: ctx.usdc_mint,
        user_share_account: derive_ata(&user.pubkey(), &ctx.share_mint_pda),
        user_usdc_account: derive_ata(&user.pubkey(), &ctx.usdc_mint),
        vault_usdc: ctx.vault_usdc,
        associated_token_program: ata_program_id(),
        token_program: token_program_id(),
        system_program: system_program::ID,
    }
    .to_account_metas(None);
    metas.extend(remaining);
    Instruction::new_with_bytes(
        ctx.fund_program_id,
        &managed_fund::instruction::Withdraw {
            shares_to_burn: shares,
            min_usdc_out,
        }
        .data(),
        metas,
    )
}

#[test]
fn test_set_weight_retire() {
    let mut ctx = setup_full();
    standard_fund(&mut ctx);

    // Retire NVDAx by setting its target weight to zero. Total drops to 4000, so the
    // fund is under-allocated and stops accepting deposits.
    set_weight(&mut ctx, 1, 0).unwrap();
    let fund = read_fund(&ctx);
    assert_eq!(fund.total_weight_bps, 4000);
    assert_eq!(read_asset_config(&ctx, 1).weight_bps, 0);

    let user = fund_user(&mut ctx, 100_000_000);
    let ix = deposit_instruction(&ctx, &user, 100_000_000, 1, deposit_remaining(&ctx));
    let r =
        send_transaction_from_instructions(&mut ctx.svm, vec![ix], &[&user], &user.pubkey(), None);
    assert_program_error(
        r,
        FundError::FundNotFullyAllocated,
        "an under-allocated (retired) fund must reject deposits",
    );

    // Reassign the freed weight to TSLAx (back to 100%); deposits reopen and now deploy
    // entirely into TSLAx, never touching the retired NVDAx vault. Fresh blockhash so
    // the retry is not byte-identical to the reverted attempt.
    set_weight(&mut ctx, 0, 10_000).unwrap();
    ctx.svm.expire_blockhash();
    do_deposit(&mut ctx, &user, 100_000_000, 1);
    // 100 USDC / 250 = 0.4 TSLAx, nothing to NVDAx, no idle USDC.
    assert_eq!(
        get_token_account_balance(&ctx.svm, &ctx.vault_tsla).unwrap(),
        40_000_000
    );
    assert_eq!(
        get_token_account_balance(&ctx.svm, &ctx.vault_nvda).unwrap(),
        0
    );
    assert_eq!(
        get_token_account_balance(&ctx.svm, &ctx.vault_usdc).unwrap(),
        0
    );
}

#[test]
fn test_set_weight_rejects_overflow() {
    let mut ctx = setup_full();
    standard_fund(&mut ctx);
    // TSLAx 4000 + NVDAx 6000 = 10000. Raising TSLAx to 6000 would total 12000.
    let r = set_weight(&mut ctx, 0, 6000);
    assert_program_error(
        r,
        FundError::WeightOverflow,
        "weight change pushing total over 10000 must revert",
    );
}

#[test]
fn test_set_weight_rejects_non_manager() {
    let mut ctx = setup_full();
    standard_fund(&mut ctx);

    let intruder = create_wallet(&mut ctx.svm, 10_000_000_000).unwrap();
    let ix = Instruction::new_with_bytes(
        ctx.fund_program_id,
        &managed_fund::instruction::SetWeight { weight_bps: 0 }.data(),
        managed_fund::accounts::SetWeightAccountConstraints {
            manager: intruder.pubkey(),
            fund: ctx.fund_pda,
            asset_config: ctx.asset_config(1),
        }
        .to_account_metas(None),
    );
    let r = send_transaction_from_instructions(
        &mut ctx.svm,
        vec![ix],
        &[&intruder],
        &intruder.pubkey(),
        None,
    );
    // The manager is bound to the fund's stored `manager` by an Anchor
    // constraint, so the refusal is Anchor's, not one of the program's errors.
    assert_anchor_error(
        r,
        anchor_lang::ErrorCode::ConstraintAddress,
        "only the manager may set weights",
    );
}

/// The whole lifecycle with the exact figures the book's Managed Fund chapter narrates: deposit and
/// auto-deploy, a price move, a rebalance back to target, a second depositor priced at
/// the new NAV, a year's fee, and an in-kind withdrawal.
#[test]
fn test_full_lifecycle() {
    let mut ctx = setup_full();
    standard_fund(&mut ctx);

    // Alice deposits 900 USDC -> a supply of 900,000,000 shares, all hers but
    // the locked minimum, deployed to 1.44 TSLAx + 3.0 NVDAx.
    let alice = fund_user(&mut ctx, 900_000_000);
    let alice_share = do_deposit(&mut ctx, &alice, 900_000_000, 1);
    assert_eq!(
        get_token_account_balance(&ctx.svm, &alice_share).unwrap(),
        900_000_000 - LOCKED_SHARES
    );
    assert_eq!(
        get_token_account_balance(&ctx.svm, &ctx.vault_tsla).unwrap(),
        144_000_000
    );
    assert_eq!(
        get_token_account_balance(&ctx.svm, &ctx.vault_nvda).unwrap(),
        300_000_000
    );

    assert_holdings_match_vaults(&ctx);

    // NVDAx 180 -> 200; basket drifts to 37.5 / 62.5. Rebalance back to 40/60.
    set_nvda_price(&mut ctx, 20_000_000_000, 200_000_000);
    do_rebalance(&mut ctx, 1, 0);
    assert_holdings_match_vaults(&ctx);
    assert_eq!(
        get_token_account_balance(&ctx.svm, &ctx.vault_tsla).unwrap(),
        153_600_000
    );
    assert_eq!(
        get_token_account_balance(&ctx.svm, &ctx.vault_nvda).unwrap(),
        288_000_000
    );

    // Bob deposits 480 USDC at NAV 960 -> 450,000,000 shares, deployed 40/60.
    let bob = fund_user(&mut ctx, 480_000_000);
    let bob_share = do_deposit(&mut ctx, &bob, 480_000_000, 1);
    assert_eq!(
        get_token_account_balance(&ctx.svm, &bob_share).unwrap(),
        450_000_000
    );
    assert_eq!(
        get_token_account_balance(&ctx.svm, &ctx.vault_tsla).unwrap(),
        230_400_000
    );
    assert_eq!(
        get_token_account_balance(&ctx.svm, &ctx.vault_nvda).unwrap(),
        432_000_000
    );

    assert_holdings_match_vaults(&ctx);

    // A year passes; the manager collects 1% of the 1,350,000,000 supply =
    // 13,500,000, exactly: nothing to round.
    advance_one_year(&mut ctx);
    let manager_share = do_collect_fees(&mut ctx);
    assert_eq!(
        get_token_account_balance(&ctx.svm, &manager_share).unwrap(),
        13_500_000
    );
    assert_eq!(read_fund(&ctx).total_shares, 1_363_500_000);

    // Alice withdraws all 899,999,000 of her shares in kind: her
    // 899.999/1363.5 slice of each vault, floored: 1.52079038 TSLAx and
    // 2.85148198 NVDAx.
    do_withdraw(&mut ctx, &alice, 900_000_000 - LOCKED_SHARES, 0);
    assert_eq!(
        get_token_account_balance(&ctx.svm, &derive_ata(&alice.pubkey(), &ctx.tsla_mint)).unwrap(),
        152_079_038
    );
    assert_eq!(
        get_token_account_balance(&ctx.svm, &derive_ata(&alice.pubkey(), &ctx.nvda_mint)).unwrap(),
        285_148_198
    );
    assert_eq!(
        get_token_account_balance(&ctx.svm, &derive_ata(&alice.pubkey(), &ctx.usdc_mint)).unwrap(),
        0
    );
    assert_eq!(read_fund(&ctx).total_shares, 463_500_000 + LOCKED_SHARES);
    assert_holdings_match_vaults(&ctx);
}

/// The first-depositor inflation attack: a dust deposit, then a donation straight
/// into the fund's USDC vault, then a 1,000 USDC deposit with no
/// `minimum_shares` floor. The program prices shares from the holdings it has
/// recorded, so the donation changes the vault's balance and nothing the
/// handler reads: the victim gets exactly the shares they would have got without
/// it, and the donated USDC stays in the vault outside the fund. Modeled on the
/// lending example's `raw_token_donation_does_not_inflate_exchange_rate`.
#[test]
fn test_donation_does_not_inflate_share_price() {
    let mut ctx = setup_full();
    standard_fund(&mut ctx);

    let donation = 1_000_000_000u64; // 1,000 USDC
    let victim_deposit = 1_000_000_000u64; // 1,000 USDC

    // The attacker opens the fund with the smallest deposit that mints them a
    // share: one minor unit more than the shares the first deposit locks. The
    // 40/60 legs deploy 400 and 600 of the 1,001 minor units and the last one
    // stays in the USDC vault, recorded.
    let attacker_deposit = LOCKED_SHARES + 1;
    let attacker = fund_user(&mut ctx, attacker_deposit + donation);
    let attacker_share = do_deposit(&mut ctx, &attacker, attacker_deposit, 0);
    assert_eq!(
        get_token_account_balance(&ctx.svm, &attacker_share).unwrap(),
        1
    );
    assert_eq!(read_fund(&ctx).total_shares, attacker_deposit);
    assert_eq!(read_fund(&ctx).usdc_holdings, 1);

    // The donation lands in the vault without going through the deposit handler.
    donate_usdc(&mut ctx, &attacker, donation);
    assert_eq!(
        get_token_account_balance(&ctx.svm, &ctx.vault_usdc).unwrap(),
        1 + donation
    );
    assert_eq!(
        read_fund(&ctx).usdc_holdings,
        1,
        "a donation is not recorded"
    );

    // The victim deposits 1,000 USDC with no floor. The swaps add 999,999,999
    // minor units of value (the NVDAx bought is worth a fraction of a minor
    // unit under 600 USDC, floored). Priced off the recorded NAV of 1,001 minor
    // units against 1,001 shares: 999,999,999 shares, the same as with no
    // donation at all. Read off the vault balances it would have been
    // 999,999,999 * 1,001 / 1,000,001,001 = 1,000.
    let victim = fund_user(&mut ctx, victim_deposit);
    let victim_share = do_deposit(&mut ctx, &victim, victim_deposit, 0);
    let victim_shares = get_token_account_balance(&ctx.svm, &victim_share).unwrap();
    assert_eq!(victim_shares, victim_deposit - 1);

    // The victim redeems everything in kind: all but rounding dust of the 1,000
    // USDC they put in.
    do_withdraw(&mut ctx, &victim, victim_shares, 0);
    let victim_value = value_in_usdc(&ctx, &victim.pubkey());
    assert!(
        victim_value + 1_000 >= victim_deposit,
        "victim got back {victim_value} of {victim_deposit}"
    );

    // The attacker redeems their one share for its slice of the recorded
    // holdings left, under a tenth of a cent. The donation is never paid out,
    // and the locked shares stay in the supply.
    do_withdraw(&mut ctx, &attacker, 1, 0);
    let attacker_value = value_in_usdc(&ctx, &attacker.pubkey());
    assert!(
        attacker_value < 1_000,
        "attacker got back {attacker_value} minor units"
    );
    assert_eq!(read_fund(&ctx).total_shares, LOCKED_SHARES);
    assert!(get_token_account_balance(&ctx.svm, &ctx.vault_usdc).unwrap() >= donation);
}

/// A deposit leg that spends USDC and buys none of its asset would mint shares
/// against no recorded value. With TSLAx at 100% and $250, a one-minor-unit
/// deposit is worth one share and swaps its minor unit for zero TSLAx, so the
/// deposit must be refused.
#[test]
fn test_deposit_rejects_leg_that_buys_nothing() {
    let mut ctx = setup_full();
    tsla_only_fund(&mut ctx);
    set_weight(&mut ctx, 0, 10_000).unwrap();

    // A deposit large enough to buy some TSLAx goes through: 1 USDC buys 0.004.
    let user = fund_user(&mut ctx, 1_000_000);
    do_deposit_tsla_only(&mut ctx, &user, 1_000_000, 1);
    assert_eq!(read_fund(&ctx).asset_holdings[0], 400_000);
    let before = read_fund(&ctx);

    let attacker = fund_user(&mut ctx, 1);
    let ix = deposit_instruction(&ctx, &attacker, 1, 0, deposit_remaining_tsla(&ctx));
    let r = send_transaction_from_instructions(
        &mut ctx.svm,
        vec![ix],
        &[&attacker],
        &attacker.pubkey(),
        None,
    );
    let err = format!(
        "{:?}",
        r.expect_err("a leg that buys nothing must revert the deposit")
    );
    assert!(
        err.contains(&program_error(FundError::DepositTooSmall)),
        "{err}"
    );
    assert_eq!(read_fund(&ctx).total_shares, before.total_shares);
    assert_eq!(read_fund(&ctx).asset_holdings[0], before.asset_holdings[0]);
}

/// A fund's first deposit is priced 1:1 and locks `MINIMUM_SHARES` of itself:
/// they are counted in the supply and minted to nobody. A first deposit no
/// larger than that would leave its depositor with no shares, so it is refused.
#[test]
fn test_first_deposit_locks_minimum_shares() {
    let mut ctx = setup_full();
    standard_fund(&mut ctx);

    for too_small in [1, LOCKED_SHARES - 1] {
        let user = fund_user(&mut ctx, too_small);
        let ix = deposit_instruction(&ctx, &user, too_small, 0, deposit_remaining(&ctx));
        assert_program_error(
            send_transaction_from_instructions(
                &mut ctx.svm,
                vec![ix],
                &[&user],
                &user.pubkey(),
                None,
            ),
            FundError::FirstDepositTooSmall,
            "a first deposit below the locked minimum must fail",
        );
    }
    let user = fund_user(&mut ctx, LOCKED_SHARES);
    let ix = deposit_instruction(&ctx, &user, LOCKED_SHARES, 0, deposit_remaining(&ctx));
    assert_program_error(
        send_transaction_from_instructions(&mut ctx.svm, vec![ix], &[&user], &user.pubkey(), None),
        FundError::ZeroSharesMinted,
        "a first deposit that is all locked shares must fail",
    );
    assert_eq!(read_fund(&ctx).total_shares, 0);

    // 1 USDC: the supply is the whole deposit and the depositor holds all of it
    // but the locked shares, which no withdrawal can take out.
    let amount = 1_000_000u64;
    let user = fund_user(&mut ctx, amount);
    let user_share = do_deposit(&mut ctx, &user, amount, amount - LOCKED_SHARES);
    let shares = get_token_account_balance(&ctx.svm, &user_share).unwrap();
    assert_eq!(shares, amount - LOCKED_SHARES);
    assert_eq!(read_fund(&ctx).total_shares, amount);

    do_withdraw(&mut ctx, &user, shares, 0);
    let fund = read_fund(&ctx);
    assert_eq!(fund.total_shares, LOCKED_SHARES);
    assert!(fund.asset_holdings[0] > 0 && fund.asset_holdings[1] > 0);
    assert_holdings_match_vaults(&ctx);
}

/// Transfer `amount` of `mint` from the donor's token account straight into a
/// fund vault, never calling a handler.
fn donate_token(
    ctx: &mut TestContext,
    donor: &Keypair,
    mint: &Address,
    vault: &Address,
    amount: u64,
) {
    let ix = spl_token::instruction::transfer(
        &spl_token::ID,
        &derive_ata(&donor.pubkey(), mint),
        vault,
        &donor.pubkey(),
        &[],
        amount,
    )
    .unwrap();
    send_transaction_from_instructions(&mut ctx.svm, vec![ix], &[donor], &donor.pubkey(), None)
        .unwrap();
}

/// A fund sitting at its target weights has nothing to rebalance, in either
/// direction, so nobody can trade it.
#[test]
fn test_rebalance_refuses_fund_at_target() {
    let mut ctx = setup_full();
    standard_fund(&mut ctx);
    let alice = fund_user(&mut ctx, 900_000_000);
    do_deposit(&mut ctx, &alice, 900_000_000, 1);

    assert_program_error(
        try_rebalance(&mut ctx, 1, 0),
        FundError::DriftBelowThreshold,
        "a fund at target must not sell NVDAx",
    );
    assert_program_error(
        try_rebalance(&mut ctx, 0, 1),
        FundError::DriftBelowThreshold,
        "a fund at target must not sell TSLAx",
    );
}

/// Drift smaller than the fund's threshold is not worth the slippage of a
/// trade, so the rebalance is refused.
#[test]
fn test_rebalance_refuses_drift_below_threshold() {
    let mut ctx = setup_full();
    standard_fund(&mut ctx);
    let alice = fund_user(&mut ctx, 900_000_000);
    do_deposit(&mut ctx, &alice, 900_000_000, 1);

    // NVDAx 180 -> 185: 555 of a 915 fund is 60.66%, 0.66 points over its 60%
    // target and under the two-point threshold.
    set_nvda_price(&mut ctx, 18_500_000_000, 185_000_000);
    assert_program_error(
        try_rebalance(&mut ctx, 1, 0),
        FundError::DriftBelowThreshold,
        "drift under the threshold must not trade",
    );
    assert_eq!(read_fund(&ctx).asset_holdings[1], 300_000_000);
}

/// Churn: once a rebalance has restored the weights, calling it again, in
/// either direction, finds nothing to do. Nobody can trade the fund back and
/// forth to bleed it through slippage.
#[test]
fn test_rebalance_cannot_churn() {
    let mut ctx = setup_full();
    standard_fund(&mut ctx);
    let alice = fund_user(&mut ctx, 900_000_000);
    do_deposit(&mut ctx, &alice, 900_000_000, 1);

    set_nvda_price(&mut ctx, 20_000_000_000, 200_000_000);
    do_rebalance(&mut ctx, 1, 0);
    let after_first = read_fund(&ctx);

    ctx.svm.expire_blockhash();
    assert_program_error(
        try_rebalance(&mut ctx, 1, 0),
        FundError::DriftBelowThreshold,
        "a second rebalance must find nothing to sell",
    );
    assert_program_error(
        try_rebalance(&mut ctx, 0, 1),
        FundError::DriftBelowThreshold,
        "rebalancing back the other way must be refused",
    );
    let after_retries = read_fund(&ctx);
    assert_eq!(after_retries.asset_holdings, after_first.asset_holdings);
    assert_eq!(after_retries.usdc_holdings, after_first.usdc_holdings);
}

/// A third basket asset the router can trade: its own mint (the router holds
/// the mint authority), router rate, Pyth feed, and registry approval.
struct ExtraAsset {
    mint: Address,
    approved: Address,
    vault: Address,
    rate_pda: Address,
    feed: Address,
}

fn create_routable_asset(ctx: &mut TestContext, price: i64, rate: u64) -> ExtraAsset {
    let mint = create_token_mint(&mut ctx.svm, &ctx.payer, ASSET_DECIMALS, None, None).unwrap();
    let ix = spl_token::instruction::set_authority(
        &spl_token::ID,
        &mint,
        Some(&ctx.router_config_pda),
        spl_token::instruction::AuthorityType::MintTokens,
        &ctx.payer.pubkey(),
        &[],
    )
    .unwrap();
    send_transaction_from_instructions(
        &mut ctx.svm,
        vec![ix],
        &[&ctx.payer],
        &ctx.payer.pubkey(),
        None,
    )
    .unwrap();
    let (rate_pda, _) =
        Address::find_program_address(&[b"rate", mint.as_ref()], &ctx.router_program_id);
    set_router_rate(ctx, mint, rate, rate_pda);
    let feed = Keypair::new().pubkey();
    set_price_feed(&mut ctx.svm, feed, price);
    let (approved, _) = Address::find_program_address(
        &[b"approved_asset", ctx.registry_pda.as_ref(), mint.as_ref()],
        &ctx.fund_program_id,
    );
    let ix = Instruction::new_with_bytes(
        ctx.fund_program_id,
        &managed_fund::instruction::ApproveAsset { price_feed: feed }.data(),
        managed_fund::accounts::ApproveAssetAccountConstraints {
            authority: ctx.payer.pubkey(),
            registry: ctx.registry_pda,
            asset_mint: mint,
            approved_asset: approved,
            system_program: system_program::ID,
        }
        .to_account_metas(None),
    );
    send_transaction_from_instructions(
        &mut ctx.svm,
        vec![ix],
        &[&ctx.payer],
        &ctx.payer.pubkey(),
        None,
    )
    .unwrap();
    let vault = derive_ata(&ctx.fund_pda, &mint);
    ExtraAsset {
        mint,
        approved,
        vault,
        rate_pda,
        feed,
    }
}

/// The buy side must be under its target: a rebalance cannot pour the sale into
/// an asset already at or over its weight. Two assets cannot show this, since
/// when one is over its target the other is under by the same amount, so the
/// fund here holds a third, at 40/40/20.
#[test]
fn test_rebalance_refuses_buying_overweight_asset() {
    let mut ctx = setup_full();
    let router = ctx.router_program_id;
    init_fund(&mut ctx, FEE_BPS, SLIPPAGE_BPS, router);
    let third = create_routable_asset(&mut ctx, 10_000_000_000, 100_000_000); // $100
    let (tm, wt, vt) = (ctx.tsla_mint, ctx.approved_tsla, ctx.vault_tsla);
    add_asset(&mut ctx, 0, tm, wt, vt, 4000).unwrap();
    let (nm, wn, vn) = (ctx.nvda_mint, ctx.approved_nvda, ctx.vault_nvda);
    add_asset(&mut ctx, 1, nm, wn, vn, 4000).unwrap();
    add_asset(&mut ctx, 2, third.mint, third.approved, third.vault, 2000).unwrap();

    let mut remaining = deposit_remaining(&ctx);
    remaining.extend(asset_deposit_metas(
        ctx.asset_config(2),
        third.vault,
        third.mint,
        third.rate_pda,
        third.feed,
    ));
    let alice = fund_user(&mut ctx, 1_000_000_000);
    let ix = deposit_instruction(&ctx, &alice, 1_000_000_000, 1, remaining.clone());
    send_transaction_from_instructions(&mut ctx.svm, vec![ix], &[&alice], &alice.pubkey(), None)
        .unwrap();

    // NVDAx and the third asset both rise 30%. NVDAx is about $520 of $1,180
    // against a $472 target; the third asset $260 against $236; TSLAx $400
    // against $472. NVDAx is over by more than the threshold, the third asset
    // is over too, and only TSLAx is under.
    set_nvda_price(&mut ctx, 23_400_000_000, 234_000_000);
    set_price_feed(&mut ctx.svm, third.feed, 13_000_000_000);
    set_router_rate(&mut ctx, third.mint, 130_000_000, third.rate_pda);

    let stranger = create_wallet(&mut ctx.svm, 1_000_000_000).unwrap();
    let into_third = rebalance_instruction_with(&ctx, &stranger, 1, 2, remaining.clone());
    let r = send_transaction_from_instructions(
        &mut ctx.svm,
        vec![into_third],
        &[&stranger],
        &stranger.pubkey(),
        None,
    );
    assert_program_error(
        r,
        FundError::NotUnderweight,
        "an over-weight asset must not be bought",
    );

    // Naming the same asset on both sides is refused outright.
    let into_itself = rebalance_instruction_with(&ctx, &stranger, 1, 1, remaining.clone());
    let r = send_transaction_from_instructions(
        &mut ctx.svm,
        vec![into_itself],
        &[&stranger],
        &stranger.pubkey(),
        None,
    );
    assert_program_error(
        r,
        FundError::SameMint,
        "an asset must not be sold into itself",
    );

    // Selling NVDAx into TSLAx, the asset that is under, goes through.
    let into_tsla = rebalance_instruction_with(&ctx, &stranger, 1, 0, remaining);
    send_transaction_from_instructions(
        &mut ctx.svm,
        vec![into_tsla],
        &[&stranger],
        &stranger.pubkey(),
        None,
    )
    .unwrap();
    assert!(read_fund(&ctx).asset_holdings[0] > 160_000_000);
}

/// A rebalance values every asset, so it needs every asset's accounts, as a
/// deposit does.
#[test]
fn test_rebalance_rejects_incomplete_assets() {
    let mut ctx = setup_full();
    standard_fund(&mut ctx);
    let alice = fund_user(&mut ctx, 900_000_000);
    do_deposit(&mut ctx, &alice, 900_000_000, 1);
    set_nvda_price(&mut ctx, 20_000_000_000, 200_000_000);

    let stranger = create_wallet(&mut ctx.svm, 1_000_000_000).unwrap();
    let mut ix = rebalance_instruction(&ctx, &stranger, 1, 0);
    ix.accounts.truncate(ix.accounts.len() - 5);
    let r = send_transaction_from_instructions(
        &mut ctx.svm,
        vec![ix],
        &[&stranger],
        &stranger.pubkey(),
        None,
    );
    assert_program_error(
        r,
        FundError::IncompleteAssetAccounts,
        "a rebalance missing an asset must revert",
    );
}

/// Setting a weight to zero retires an asset, and a rebalance then sells all of
/// it, however little is left: a retired asset needs no threshold, because
/// selling it to zero is a trade that can happen only once.
#[test]
fn test_rebalance_sells_retired_asset() {
    let mut ctx = setup_full();
    standard_fund(&mut ctx);
    let alice = fund_user(&mut ctx, 900_000_000);
    do_deposit(&mut ctx, &alice, 900_000_000, 1);

    // Maria retires NVDAx and moves its weight to TSLAx.
    set_weight(&mut ctx, 1, 0).unwrap();
    set_weight(&mut ctx, 0, 10_000).unwrap();

    // NVDAx falls to $1, so the 3 NVDAx left are $3 of a $363 fund: under one
    // percentage point, below the two-point threshold.
    set_nvda_price(&mut ctx, 100_000_000, 1_000_000);
    do_rebalance(&mut ctx, 1, 0);

    // All 3 NVDAx sold for 3 USDC, which bought 0.012 TSLAx.
    let fund = read_fund(&ctx);
    assert_eq!(fund.asset_holdings[1], 0);
    assert_eq!(fund.asset_holdings[0], 145_200_000);
    assert_eq!(fund.usdc_holdings, 0);
    assert_holdings_match_vaults(&ctx);

    ctx.svm.expire_blockhash();
    assert_program_error(
        try_rebalance(&mut ctx, 1, 0),
        FundError::DriftBelowThreshold,
        "a retired asset already sold has nothing left to sell",
    );
}

/// Donations can neither force a rebalance nor pay for one. Donated NVDAx is not
/// recorded, so it cannot push NVDAx over its target; donated USDC is never
/// spent, because the buy leg invests only what the sale brought in.
#[test]
fn test_rebalance_ignores_donations() {
    let mut ctx = setup_full();
    standard_fund(&mut ctx);
    let alice = fund_user(&mut ctx, 900_000_000);
    do_deposit(&mut ctx, &alice, 900_000_000, 1);

    // The donor gets NVDAx the way anyone can: deposit, then withdraw in kind.
    let donor = fund_user(&mut ctx, 200_000_000);
    let donor_share = do_deposit(&mut ctx, &donor, 100_000_000, 1);
    let donor_shares = get_token_account_balance(&ctx.svm, &donor_share).unwrap();
    do_withdraw(&mut ctx, &donor, donor_shares, 0);
    let donated_nvda =
        get_token_account_balance(&ctx.svm, &derive_ata(&donor.pubkey(), &ctx.nvda_mint)).unwrap();
    assert!(donated_nvda > 0);
    let (nvda_mint, vault_nvda, usdc_mint, vault_usdc) =
        (ctx.nvda_mint, ctx.vault_nvda, ctx.usdc_mint, ctx.vault_usdc);
    donate_token(&mut ctx, &donor, &nvda_mint, &vault_nvda, donated_nvda);
    donate_token(&mut ctx, &donor, &usdc_mint, &vault_usdc, 100_000_000);

    // Counted, the donated NVDAx would put NVDAx far over its target. Recorded
    // holdings are still 40/60, so there is nothing to rebalance.
    assert_program_error(
        try_rebalance(&mut ctx, 1, 0),
        FundError::DriftBelowThreshold,
        "donated NVDAx must not force a trade",
    );

    // A real price move does drift the fund, and the rebalance spends only
    // what its sale brought in: the donated USDC is still in the vault, outside
    // the recorded holdings.
    set_nvda_price(&mut ctx, 20_000_000_000, 200_000_000);
    ctx.svm.expire_blockhash();
    do_rebalance(&mut ctx, 1, 0);
    let fund = read_fund(&ctx);
    assert_eq!(fund.usdc_holdings, 0);
    assert_eq!(
        get_token_account_balance(&ctx.svm, &ctx.vault_usdc).unwrap(),
        100_000_000
    );
    assert_eq!(
        fund.asset_holdings[1] + donated_nvda,
        get_token_account_balance(&ctx.svm, &ctx.vault_nvda).unwrap()
    );
}

/// The threshold is fixed at creation, within bounds: a manager cannot set it
/// near zero, where the fund would trade on every small move, or so high that
/// the target weights stop describing the fund.
#[test]
fn test_initialize_rejects_threshold_out_of_range() {
    use managed_fund::instructions::initialize_fund::{
        MAX_REBALANCE_THRESHOLD_BPS, MIN_REBALANCE_THRESHOLD_BPS,
    };
    let mut ctx = setup_full();
    let router = ctx.router_program_id;
    for threshold in [
        0,
        MIN_REBALANCE_THRESHOLD_BPS - 1,
        MAX_REBALANCE_THRESHOLD_BPS + 1,
    ] {
        let ix = initialize_fund_instruction(&ctx, FEE_BPS, SLIPPAGE_BPS, threshold, router);
        let r = send_transaction_from_instructions(
            &mut ctx.svm,
            vec![ix],
            &[&ctx.manager],
            &ctx.manager.pubkey(),
            None,
        );
        assert_program_error(
            r,
            FundError::RebalanceThresholdOutOfRange,
            "a threshold outside the bounds must be rejected",
        );
        ctx.svm.expire_blockhash();
    }
    init_fund(&mut ctx, FEE_BPS, SLIPPAGE_BPS, router);
    assert_eq!(
        read_fund(&ctx).rebalance_threshold_bps,
        REBALANCE_THRESHOLD_BPS
    );
}

/// Valuation scales by each asset's decimals and each feed's exponent. TSLAx
/// here keeps its eight decimals but is priced by a Pyth equity feed with
/// exponent -5, so it differs from the story in exponent only, while NVDAx
/// keeps its -8 feed and USDC its six decimals. Assuming -8 would value
/// Alice's 1.44 TSLAx at $360 * 1,000, and Bob's deposit would buy almost no
/// shares. Scaled correctly, every figure matches the story.
#[test]
fn test_valuation_scales_by_decimals_and_exponent() {
    run_story_with_tsla_decimals(ASSET_DECIMALS);
}

/// The same story with TSLAx at nine decimals on the exponent -5 feed, so the
/// decimals vary as well as the exponent: assuming eight decimals and -8 would
/// value Alice's 1.44 TSLAx at $360 * 10 * 1,000. The share counts are the
/// story's; only the TSLAx holdings carry the extra digit.
#[test]
fn test_valuation_scales_by_nine_decimals_and_exponent() {
    run_story_with_tsla_decimals(9);
}

/// Runs the story's deposit, rebalance and second deposit with TSLAx minted at
/// `tsla_decimals` and priced by an exponent -5 feed, asserting the story's
/// share counts and the holdings in each asset's minor units.
fn run_story_with_tsla_decimals(tsla_decimals: u8) {
    let mut ctx = setup_with_tsla_decimals(tsla_decimals);
    write_price_feed(&mut ctx.svm, ctx.price_feed_tsla, 25_000_000, -5, 1); // $250
    standard_fund(&mut ctx);
    assert_eq!(read_asset_config(&ctx, 0).decimals, tsla_decimals);
    assert_eq!(read_asset_config(&ctx, 1).decimals, ASSET_DECIMALS);
    // One whole TSLAx in minor units; 1.44 TSLAx is 144_000_000 at eight
    // decimals and 1_440_000_000 at nine.
    let tsla_unit = 10u64.pow(u32::from(tsla_decimals));

    // Alice's 900 USDC deploys to 1.44 TSLAx and 3 NVDAx.
    let alice = fund_user(&mut ctx, 900_000_000);
    let alice_share = do_deposit(&mut ctx, &alice, 900_000_000, 1);
    assert_eq!(
        get_token_account_balance(&ctx.svm, &alice_share).unwrap(),
        900_000_000 - LOCKED_SHARES
    );
    assert_eq!(read_fund(&ctx).asset_holdings[0], 144 * tsla_unit / 100);
    assert_eq!(read_fund(&ctx).asset_holdings[1], 300_000_000);

    // NVDAx to $200. The rebalance computes its trade in the same units: 0.12
    // NVDAx sold for 24 USDC, which buys 0.096 TSLAx, back to 40/60.
    set_nvda_price(&mut ctx, 20_000_000_000, 200_000_000);
    do_rebalance(&mut ctx, 1, 0);
    assert_eq!(read_fund(&ctx).asset_holdings[0], 1_536 * tsla_unit / 1_000);
    assert_eq!(read_fund(&ctx).asset_holdings[1], 288_000_000);

    // The fund is worth $960, so Bob's 480 USDC buys 450 shares.
    let bob = fund_user(&mut ctx, 480_000_000);
    let bob_share = do_deposit(&mut ctx, &bob, 480_000_000, 1);
    assert_eq!(
        get_token_account_balance(&ctx.svm, &bob_share).unwrap(),
        450_000_000
    );
    assert_eq!(read_fund(&ctx).asset_holdings[0], 2_304 * tsla_unit / 1_000);
    assert_eq!(read_fund(&ctx).asset_holdings[1], 432_000_000);
    assert_holdings_match_vaults(&ctx);
}

/// A price the oracle is unsure of is not traded on. With NVDAx's confidence
/// interval at 2% of its price, past the 1% limit, deposit and rebalance both
/// refuse, but withdraw still pays out in kind: it reads no price, so investors
/// can always leave. A band of exactly 1% is accepted.
#[test]
fn test_wide_confidence_price_rejected() {
    let mut ctx = setup_full();
    standard_fund(&mut ctx);

    // Alice deposits 900 USDC: 1.44 TSLAx + 3.0 NVDAx at 40/60.
    let alice = fund_user(&mut ctx, 900_000_000);
    do_deposit(&mut ctx, &alice, 900_000_000, 1);

    // NVDAx rises to $200, so the fund has drifted and needs a rebalance. Then
    // its feed reports a $4 confidence interval: 2% of the price.
    set_nvda_price(&mut ctx, 20_000_000_000, 200_000_000);
    write_price_feed_with_confidence(
        &mut ctx.svm,
        ctx.price_feed_nvda,
        20_000_000_000,
        400_000_000,
        PYTH_EXPONENT,
        1,
    );

    let bob = fund_user(&mut ctx, 480_000_000);
    let ix = deposit_instruction(&ctx, &bob, 480_000_000, 1, deposit_remaining(&ctx));
    assert_program_error(
        send_transaction_from_instructions(&mut ctx.svm, vec![ix], &[&bob], &bob.pubkey(), None),
        FundError::OracleConfidenceTooWide,
        "a deposit priced from a wide-confidence feed must fail",
    );
    assert_program_error(
        try_rebalance(&mut ctx, 1, 0),
        FundError::OracleConfidenceTooWide,
        "a rebalance priced from a wide-confidence feed must fail",
    );

    // Withdraw reads no price: Alice takes half her shares out in kind.
    do_withdraw(&mut ctx, &alice, 450_000_000, 0);
    assert_eq!(
        get_token_account_balance(&ctx.svm, &derive_ata(&alice.pubkey(), &ctx.tsla_mint)).unwrap(),
        72_000_000
    );
    assert_eq!(
        get_token_account_balance(&ctx.svm, &derive_ata(&alice.pubkey(), &ctx.nvda_mint)).unwrap(),
        150_000_000
    );

    // A $2 interval is exactly 1% of the price, which is accepted: the
    // rebalance sells 0.06 NVDAx for 12 USDC and buys 0.048 TSLAx.
    write_price_feed_with_confidence(
        &mut ctx.svm,
        ctx.price_feed_nvda,
        20_000_000_000,
        200_000_000,
        PYTH_EXPONENT,
        1,
    );
    do_rebalance(&mut ctx, 1, 0);
    assert_eq!(read_fund(&ctx).asset_holdings[0], 76_800_000);
    assert_eq!(read_fund(&ctx).asset_holdings[1], 144_000_000);
    assert_holdings_match_vaults(&ctx);
}

/// The fund reads a Pyth update at fixed offsets that assume a fully verified
/// one. A partially verified update, signed by two of the five signers, is
/// refused with `PriceNotFullyVerified` rather than read a byte off. Rewritten
/// as fully verified at the same price, the same deposit prices exactly as
/// `test_deposit_first` does.
#[test]
fn test_partially_verified_price_rejected() {
    let mut ctx = setup_full();
    standard_fund(&mut ctx);

    let amount = 1_000_000u64; // 1 USDC
    let user = fund_user(&mut ctx, amount);
    write_partially_verified_price_feed(&mut ctx.svm, ctx.price_feed_nvda, NVDA_PRICE, 2);
    let ix = deposit_instruction(&ctx, &user, amount, amount, deposit_remaining(&ctx));
    assert_program_error(
        send_transaction_from_instructions(&mut ctx.svm, vec![ix], &[&user], &user.pubkey(), None),
        FundError::PriceNotFullyVerified,
        "a deposit priced from a partially verified update must fail",
    );

    set_price_feed(&mut ctx.svm, ctx.price_feed_nvda, NVDA_PRICE);
    ctx.svm.expire_blockhash();
    let user_share = do_deposit(&mut ctx, &user, amount, amount - LOCKED_SHARES);
    assert_eq!(
        get_token_account_balance(&ctx.svm, &user_share).unwrap(),
        amount - LOCKED_SHARES
    );
    assert_eq!(read_fund(&ctx).total_shares, amount);
    assert_eq!(
        get_token_account_balance(&ctx.svm, &ctx.vault_usdc).unwrap(),
        0
    );
    // 0.4 USDC / 250 = 0.0016 TSLAx; 0.6 USDC / 180 = 0.00333333 NVDAx (floor).
    assert_eq!(
        get_token_account_balance(&ctx.svm, &ctx.vault_tsla).unwrap(),
        160_000
    );
    assert_eq!(
        get_token_account_balance(&ctx.svm, &ctx.vault_nvda).unwrap(),
        333_333
    );
    assert_holdings_match_vaults(&ctx);
}

/// The balances a refused transaction must leave as they were: the fund's
/// three vaults, the router's USDC treasury and `token_accounts`, each read as
/// zero if it does not exist, then the fund's recorded share supply.
fn balances(ctx: &TestContext, token_accounts: &[Address]) -> Vec<u64> {
    let mut accounts = vec![
        ctx.vault_usdc,
        ctx.vault_tsla,
        ctx.vault_nvda,
        ctx.router_usdc_treasury,
    ];
    accounts.extend_from_slice(token_accounts);
    let mut balances: Vec<u64> = accounts
        .iter()
        .map(|account| get_token_account_balance(&ctx.svm, account).unwrap_or(0))
        .collect();
    balances.push(read_fund(ctx).total_shares);
    balances
}

/// Each asset is priced from the Pyth account the registry bound to it. A
/// fresh, fully verified feed for another asset is refused with
/// `InvalidPriceFeed`: with TSLAx's $250 feed in NVDAx's place, a deposit and
/// a rebalance both fail and no tokens or shares move. With NVDAx's own feed
/// the same rebalance makes `test_rebalance`'s trade.
#[test]
fn test_wrong_price_feed_rejected() {
    let mut ctx = setup_full();
    standard_fund(&mut ctx);

    // Alice deposits 900 USDC: 1.44 TSLAx + 3.0 NVDAx at 40/60. NVDAx then
    // rises to $200, so the fund has drifted and needs a rebalance.
    let alice = fund_user(&mut ctx, 900_000_000);
    do_deposit(&mut ctx, &alice, 900_000_000, 1);
    set_nvda_price(&mut ctx, 20_000_000_000, 200_000_000);

    // NVDAx's price feed is the fifth of its five accounts, the tenth overall.
    let mut remaining = deposit_remaining(&ctx);
    remaining[9] = AccountMeta::new_readonly(ctx.price_feed_tsla, false);

    let bob = fund_user(&mut ctx, 480_000_000);
    let bob_accounts = [
        derive_ata(&bob.pubkey(), &ctx.usdc_mint),
        derive_ata(&bob.pubkey(), &ctx.share_mint_pda),
    ];
    let before = balances(&ctx, &bob_accounts);

    let ix = deposit_instruction(&ctx, &bob, 480_000_000, 1, remaining.clone());
    assert_program_error(
        send_transaction_from_instructions(&mut ctx.svm, vec![ix], &[&bob], &bob.pubkey(), None),
        FundError::InvalidPriceFeed,
        "a deposit priced from another asset's feed must fail",
    );
    let stranger = create_wallet(&mut ctx.svm, 1_000_000_000).unwrap();
    let ix = rebalance_instruction_with(&ctx, &stranger, 1, 0, remaining);
    assert_program_error(
        send_transaction_from_instructions(
            &mut ctx.svm,
            vec![ix],
            &[&stranger],
            &stranger.pubkey(),
            None,
        ),
        FundError::InvalidPriceFeed,
        "a rebalance priced from another asset's feed must fail",
    );
    assert_eq!(
        balances(&ctx, &bob_accounts),
        before,
        "no tokens or shares moved"
    );

    // With NVDAx's own feed the rebalance sells 0.12 NVDAx and buys 0.096 TSLAx.
    do_rebalance(&mut ctx, 1, 0);
    assert_eq!(read_fund(&ctx).asset_holdings[0], 153_600_000);
    assert_eq!(read_fund(&ctx).asset_holdings[1], 288_000_000);
    assert_holdings_match_vaults(&ctx);
}

/// A price account too short to hold a whole Pyth price update, here cut off
/// before its eight-byte `posted_slot` at offset 125, is refused with
/// `InvalidPriceFeed` and no tokens or shares move. Written whole again at the
/// same price, the same deposit mints its shares.
#[test]
fn test_truncated_price_feed_rejected() {
    let mut ctx = setup_full();
    standard_fund(&mut ctx);

    let amount = 1_000_000u64; // 1 USDC
    let user = fund_user(&mut ctx, amount);
    let mut data = build_mock_price_update_account(
        NVDA_PRICE,
        DEFAULT_CONFIDENCE,
        PYTH_EXPONENT,
        PUBLISH_TIME,
        1,
    );
    data.truncate(125);
    write_price_feed_account(&mut ctx.svm, ctx.price_feed_nvda, data);

    let user_accounts = [
        derive_ata(&user.pubkey(), &ctx.usdc_mint),
        derive_ata(&user.pubkey(), &ctx.share_mint_pda),
    ];
    let before = balances(&ctx, &user_accounts);
    let ix = deposit_instruction(&ctx, &user, amount, amount, deposit_remaining(&ctx));
    assert_program_error(
        send_transaction_from_instructions(&mut ctx.svm, vec![ix], &[&user], &user.pubkey(), None),
        FundError::InvalidPriceFeed,
        "a deposit priced from a truncated price account must fail",
    );
    assert_eq!(
        balances(&ctx, &user_accounts),
        before,
        "no tokens or shares moved"
    );

    set_price_feed(&mut ctx.svm, ctx.price_feed_nvda, NVDA_PRICE);
    ctx.svm.expire_blockhash();
    let user_share = do_deposit(&mut ctx, &user, amount, amount - LOCKED_SHARES);
    assert_eq!(
        get_token_account_balance(&ctx.svm, &user_share).unwrap(),
        amount - LOCKED_SHARES
    );
}

/// Pyth reports a price as a signed integer. A price of zero values an asset at
/// nothing, and a negative one below nothing, so Bob's deposit would be priced
/// against a NAV missing Alice's NVDAx. Both are refused with `NegativePrice`
/// and no tokens or shares move. At NVDAx's $180 again, Bob's 480 USDC buys
/// 480,000,000 shares against Alice's 900 USDC and 900,000,000 shares.
#[test]
fn test_non_positive_price_rejected() {
    let mut ctx = setup_full();
    standard_fund(&mut ctx);

    let alice = fund_user(&mut ctx, 900_000_000);
    do_deposit(&mut ctx, &alice, 900_000_000, 1);

    let bob = fund_user(&mut ctx, 480_000_000);
    let bob_accounts = [
        derive_ata(&bob.pubkey(), &ctx.usdc_mint),
        derive_ata(&bob.pubkey(), &ctx.share_mint_pda),
    ];
    let before = balances(&ctx, &bob_accounts);
    for price in [0, -NVDA_PRICE] {
        set_price_feed(&mut ctx.svm, ctx.price_feed_nvda, price);
        ctx.svm.expire_blockhash();
        let ix = deposit_instruction(&ctx, &bob, 480_000_000, 1, deposit_remaining(&ctx));
        assert_program_error(
            send_transaction_from_instructions(
                &mut ctx.svm,
                vec![ix],
                &[&bob],
                &bob.pubkey(),
                None,
            ),
            FundError::NegativePrice,
            "a deposit priced from a price of zero or below must fail",
        );
    }
    assert_eq!(
        balances(&ctx, &bob_accounts),
        before,
        "no tokens or shares moved"
    );

    set_price_feed(&mut ctx.svm, ctx.price_feed_nvda, NVDA_PRICE);
    ctx.svm.expire_blockhash();
    let bob_share = do_deposit(&mut ctx, &bob, 480_000_000, 1);
    assert_eq!(
        get_token_account_balance(&ctx.svm, &bob_share).unwrap(),
        480_000_000
    );
}

/// A price published more than 60 seconds ago is refused with
/// `StalePriceFeed` and no tokens or shares move. Both feeds were published at
/// `PUBLISH_TIME`: at 61 seconds past it the deposit fails, and at exactly 60
/// the same deposit mints its shares.
#[test]
fn test_stale_price_rejected() {
    let mut ctx = setup_full();
    standard_fund(&mut ctx);

    let amount = 1_000_000u64; // 1 USDC
    let user = fund_user(&mut ctx, amount);
    let user_accounts = [
        derive_ata(&user.pubkey(), &ctx.usdc_mint),
        derive_ata(&user.pubkey(), &ctx.share_mint_pda),
    ];
    let before = balances(&ctx, &user_accounts);

    advance_seconds(&mut ctx, 61);
    let ix = deposit_instruction(&ctx, &user, amount, amount, deposit_remaining(&ctx));
    assert_program_error(
        send_transaction_from_instructions(&mut ctx.svm, vec![ix], &[&user], &user.pubkey(), None),
        FundError::StalePriceFeed,
        "a deposit priced from a 61-second-old price must fail",
    );
    assert_eq!(
        balances(&ctx, &user_accounts),
        before,
        "no tokens or shares moved"
    );

    advance_seconds(&mut ctx, 60);
    ctx.svm.expire_blockhash();
    let user_share = do_deposit(&mut ctx, &user, amount, amount - LOCKED_SHARES);
    assert_eq!(
        get_token_account_balance(&ctx.svm, &user_share).unwrap(),
        amount - LOCKED_SHARES
    );
}

/// Withdraw pays each asset to a token account the caller names, and each must
/// belong to the holder whose shares are burned. Alice naming Bob's TSLAx
/// account for her TSLAx is refused with `InvalidRecipient`: no shares are
/// burned and no tokens move. Named her own, the same withdrawal pays her
/// 1.44 TSLAx and 3.0 NVDAx.
#[test]
fn test_withdraw_rejects_recipient_owned_by_someone_else() {
    let mut ctx = setup_full();
    standard_fund(&mut ctx);

    let alice = fund_user(&mut ctx, 900_000_000);
    let alice_share = do_deposit(&mut ctx, &alice, 900_000_000, 1);
    let alice_tsla = create_associated_token_account(
        &mut ctx.svm,
        &alice.pubkey(),
        &ctx.tsla_mint,
        &ctx.payer,
        None,
    )
    .unwrap();
    let alice_nvda = create_associated_token_account(
        &mut ctx.svm,
        &alice.pubkey(),
        &ctx.nvda_mint,
        &ctx.payer,
        None,
    )
    .unwrap();
    let bob = create_wallet(&mut ctx.svm, 1_000_000_000).unwrap();
    let bob_tsla = create_associated_token_account(
        &mut ctx.svm,
        &bob.pubkey(),
        &ctx.tsla_mint,
        &ctx.payer,
        None,
    )
    .unwrap();

    let watched = [alice_share, alice_tsla, alice_nvda, bob_tsla];
    let before = balances(&ctx, &watched);
    let remaining = withdraw_remaining_to(&ctx, bob_tsla, alice_nvda);
    let ix = withdraw_instruction(&ctx, &alice, 900_000_000 - LOCKED_SHARES, 0, remaining);
    assert_program_error(
        send_transaction_from_instructions(
            &mut ctx.svm,
            vec![ix],
            &[&alice],
            &alice.pubkey(),
            None,
        ),
        FundError::InvalidRecipient,
        "a withdrawal paying another wallet's token account must fail",
    );
    assert_eq!(
        balances(&ctx, &watched),
        before,
        "no tokens or shares moved"
    );

    let remaining = withdraw_remaining(&ctx, &alice.pubkey());
    let ix = withdraw_instruction(&ctx, &alice, 900_000_000 - LOCKED_SHARES, 0, remaining);
    send_transaction_from_instructions(&mut ctx.svm, vec![ix], &[&alice], &alice.pubkey(), None)
        .unwrap();
    assert_eq!(
        get_token_account_balance(&ctx.svm, &alice_tsla).unwrap(),
        143_999_840,
        "all but the locked shares' slice of 1.44 TSLAx"
    );
    assert_eq!(
        get_token_account_balance(&ctx.svm, &alice_nvda).unwrap(),
        299_999_666,
        "all but the locked shares' slice of 3 NVDAx"
    );
    assert_eq!(get_token_account_balance(&ctx.svm, &bob_tsla).unwrap(), 0);
}

/// Each asset's recipient must hold that asset. Alice naming her own NVDAx
/// account for her TSLAx is refused with `InvalidRecipient`: no shares are
/// burned and no tokens move.
#[test]
fn test_withdraw_rejects_recipient_for_another_mint() {
    let mut ctx = setup_full();
    standard_fund(&mut ctx);

    let alice = fund_user(&mut ctx, 900_000_000);
    let alice_share = do_deposit(&mut ctx, &alice, 900_000_000, 1);
    let alice_nvda = create_associated_token_account(
        &mut ctx.svm,
        &alice.pubkey(),
        &ctx.nvda_mint,
        &ctx.payer,
        None,
    )
    .unwrap();

    let watched = [alice_share, alice_nvda];
    let before = balances(&ctx, &watched);
    let remaining = withdraw_remaining_to(&ctx, alice_nvda, alice_nvda);
    let ix = withdraw_instruction(&ctx, &alice, 900_000_000 - LOCKED_SHARES, 0, remaining);
    assert_program_error(
        send_transaction_from_instructions(
            &mut ctx.svm,
            vec![ix],
            &[&alice],
            &alice.pubkey(),
            None,
        ),
        FundError::InvalidRecipient,
        "a withdrawal paying TSLAx to an NVDAx account must fail",
    );
    assert_eq!(
        balances(&ctx, &watched),
        before,
        "no tokens or shares moved"
    );
}

/// Every vault is an associated token account of the fund PDA, whose address
/// comes only from the fund's index, so anyone can work out the address of a
/// fund's vault for any mint, before or after the fund exists. Mallory creates
/// the USDC vault before the fund is opened and both basket vaults before
/// their assets are added, paying the rent herself. The manager can still
/// open the fund and add both assets, and deposits are recorded as usual.
#[test]
fn test_fund_opens_when_vaults_already_exist() {
    let mut ctx = setup_full();
    let mallory = create_wallet(&mut ctx.svm, 1_000_000_000).unwrap();
    let fund_pda = ctx.fund_pda;
    for mint in [ctx.usdc_mint, ctx.tsla_mint, ctx.nvda_mint] {
        create_associated_token_account(&mut ctx.svm, &fund_pda, &mint, &mallory, None).unwrap();
    }

    standard_fund(&mut ctx);

    let amount = 1_000_000u64; // 1 USDC
    let user = fund_user(&mut ctx, amount);
    let user_share = do_deposit(&mut ctx, &user, amount, amount - LOCKED_SHARES);
    assert_eq!(
        get_token_account_balance(&ctx.svm, &user_share).unwrap(),
        amount - LOCKED_SHARES
    );
    assert_holdings_match_vaults(&ctx);
}

/// The fund's net asset value in USDC minor units, from its recorded holdings
/// at the test's starting prices, each asset rounded up as `deposit` does.
fn recorded_nav(ctx: &TestContext) -> u64 {
    let fund = read_fund(ctx);
    let scale = 10u128.pow((ASSET_DECIMALS as i32 - PYTH_EXPONENT - USDC_DECIMALS as i32) as u32);
    let in_usdc = |amount: u64, price: i64| (amount as u128 * price as u128).div_ceil(scale);
    (fund.usdc_holdings as u128
        + in_usdc(fund.asset_holdings[0], TSLA_PRICE)
        + in_usdc(fund.asset_holdings[1], NVDA_PRICE)) as u64
}

/// The share-price inflation attack that goes through `deposit` itself, so the
/// recorded holdings count every minor unit of it.
///
/// Recorded holdings stop a transfer straight into a vault from moving the
/// share price, but a deposit that mints no shares is a donation the program
/// records. Mallory gets the supply down to a single share she owns, then
/// deposits one minor unit less than that share is worth, again and again.
/// Each deposit mints `floor(amount * 1 / nav) = 0` shares and adds its USDC to
/// the holdings, so the one share roughly doubles in value every time and
/// costs her nothing: she owns the whole supply. Once the share is worth more
/// than Bob's deposit, his 1,000 USDC mints zero shares and belongs to her.
///
/// The program refuses a deposit that mints no shares, and keeps
/// `MINIMUM_SHARES` of the first deposit out of circulation, so the supply can
/// never be brought down to a handful of shares whose price one deposit moves.
#[test]
fn test_share_price_cannot_be_inflated_through_deposits() {
    let mut ctx = setup_full();
    standard_fund(&mut ctx);

    let victim_deposit = 1_000_000_000u64; // 1,000 USDC
    let attacker_funds = 10_000_000_000u64; // 10,000 USDC
    let attacker = fund_user(&mut ctx, attacker_funds);
    let attacker_share = derive_ata(&attacker.pubkey(), &ctx.share_mint_pda);
    for mint in [ctx.tsla_mint, ctx.nvda_mint] {
        create_associated_token_account(&mut ctx.svm, &attacker.pubkey(), &mint, &ctx.payer, None)
            .unwrap();
    }

    let try_deposit = |ctx: &mut TestContext, amount: u64| {
        ctx.svm.expire_blockhash();
        let ix = deposit_instruction(ctx, &attacker, amount, 0, deposit_remaining(ctx));
        send_transaction_from_instructions(
            &mut ctx.svm,
            vec![ix],
            &[&attacker],
            &attacker.pubkey(),
            None,
        )
        .is_ok()
    };
    // Burn all but one of the attacker's shares, keeping the supply as small
    // as the program allows.
    let withdraw_down_to_one_share = |ctx: &mut TestContext| {
        let held = get_token_account_balance(&ctx.svm, &attacker_share).unwrap_or(0);
        if held > 1 {
            ctx.svm.expire_blockhash();
            let remaining = withdraw_remaining(ctx, &attacker.pubkey());
            let ix = withdraw_instruction(ctx, &attacker, held - 1, 0, remaining);
            let _ = send_transaction_from_instructions(
                &mut ctx.svm,
                vec![ix],
                &[&attacker],
                &attacker.pubkey(),
                None,
            );
        }
    };

    // Open the fund with the smallest deposit the program accepts.
    if !try_deposit(&mut ctx, 1) {
        assert!(
            try_deposit(&mut ctx, managed_fund::MINIMUM_SHARES + 10),
            "the attacker's opening deposit"
        );
    }
    withdraw_down_to_one_share(&mut ctx);

    // Grow the value of each share, then burn back down to one share. Ten
    // minor units is the smallest deposit whose two legs both buy something.
    // Once a share is worth more than that, deposit one minor unit less than a
    // share: it mints nothing. Until then, deposit just under two shares'
    // worth: it mints one share and overpays for it.
    for _ in 0..80 {
        let fund = read_fund(&ctx);
        if recorded_nav(&ctx) / fund.total_shares > victim_deposit {
            break;
        }
        let share_price = recorded_nav(&ctx).div_ceil(fund.total_shares);
        let amount = if share_price > 10 {
            share_price - 1
        } else {
            (2 * share_price - 1).max(10)
        };
        try_deposit(&mut ctx, amount);
        withdraw_down_to_one_share(&mut ctx);
    }

    // Bob deposits 1,000 USDC with no floor of his own, then redeems
    // whatever shares he was given.
    let victim = fund_user(&mut ctx, victim_deposit);
    ctx.svm.expire_blockhash();
    let ix = deposit_instruction(&ctx, &victim, victim_deposit, 0, deposit_remaining(&ctx));
    let deposited = send_transaction_from_instructions(
        &mut ctx.svm,
        vec![ix],
        &[&victim],
        &victim.pubkey(),
        None,
    )
    .is_ok();
    if deposited {
        let victim_shares =
            get_token_account_balance(&ctx.svm, &derive_ata(&victim.pubkey(), &ctx.share_mint_pda))
                .unwrap();
        if victim_shares > 0 {
            do_withdraw(&mut ctx, &victim, victim_shares, 0);
        }
    }
    let victim_value = value_in_usdc(&ctx, &victim.pubkey());
    assert!(
        victim_value + 1_000 >= victim_deposit,
        "victim got back {victim_value} of {victim_deposit}"
    );

    // Mallory redeems everything she holds: she is left with no more than she
    // started with.
    let held = get_token_account_balance(&ctx.svm, &attacker_share).unwrap_or(0);
    if held > 0 {
        ctx.svm.expire_blockhash();
        let remaining = withdraw_remaining(&ctx, &attacker.pubkey());
        let ix = withdraw_instruction(&ctx, &attacker, held, 0, remaining);
        send_transaction_from_instructions(
            &mut ctx.svm,
            vec![ix],
            &[&attacker],
            &attacker.pubkey(),
            None,
        )
        .unwrap();
    }
    let attacker_value = value_in_usdc(&ctx, &attacker.pubkey());
    assert!(
        attacker_value <= attacker_funds,
        "attacker turned {attacker_funds} into {attacker_value}"
    );
    assert_holdings_match_vaults(&ctx);
}

/// A deposit worth less than one share mints `floor(amount * shares / nav) = 0`
/// shares. Accepting it would take the depositor's USDC and give nothing back,
/// which is also the donation the inflation attack above is built from, so the
/// program refuses it.
#[test]
fn test_deposit_rejects_zero_shares() {
    let mut ctx = setup_full();
    standard_fund(&mut ctx);

    let alice = fund_user(&mut ctx, 1_000_000_000);
    do_deposit(&mut ctx, &alice, 1_000_000_000, 1);

    // NVDAx doubles, so a share is now worth more than one USDC minor unit.
    set_nvda_price(&mut ctx, NVDA_PRICE * 2, NVDA_RATE * 2);
    let before = read_fund(&ctx);

    // One minor unit: both deploy legs round to zero and are skipped, and it is
    // worth less than a share.
    let bob = fund_user(&mut ctx, 1);
    let ix = deposit_instruction(&ctx, &bob, 1, 0, deposit_remaining(&ctx));
    assert_program_error(
        send_transaction_from_instructions(&mut ctx.svm, vec![ix], &[&bob], &bob.pubkey(), None),
        FundError::ZeroSharesMinted,
        "a deposit that mints no shares must fail",
    );
    let after = read_fund(&ctx);
    assert_eq!(after.total_shares, before.total_shares);
    assert_eq!(after.usdc_holdings, before.usdc_holdings);
    assert_eq!(
        get_token_account_balance(&ctx.svm, &derive_ata(&bob.pubkey(), &ctx.usdc_mint)).unwrap(),
        1
    );
}
