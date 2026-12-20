use swap_example::errors::AmmError;

use {
    anchor_lang::{
        solana_program::instruction::Instruction, system_program, Address, InstructionData,
        ToAccountMetas,
    },
    anchor_v2_testing::{litesvm::LiteSVM, Keypair, Signer},
    solana_kite::{
        create_associated_token_account, create_token_mint, create_wallet,
        get_token_account_balance, mint_tokens_to_token_account,
        send_transaction_from_instructions,
    },
};

/// Mirrors `constants::MINIMUM_LIQUIDITY`: the LP units withheld from the
/// first deposit and never minted. Deposits and withdrawals both count them as
/// supply.
const MINIMUM_LIQUIDITY: u64 = 100;

/// Mirrors `constants::BASIS_POINTS_DIVISOR`.
const BASIS_POINTS_DIVISOR: u64 = 10_000;

/// The swap fee as `swap_tokens` computes it: `input * fee_bps / 10_000`,
/// rounded up, so a fee that is not a whole number of minor units costs the
/// trader one more unit.
fn ceiled_fee(input: u64, fee_bps: u64) -> u64 {
    (input * fee_bps).div_ceil(BASIS_POINTS_DIVISOR)
}

/// The admin's slice of a fee as `swap_tokens` computes it:
/// `fee * admin_share_bps / 10_000`, rounded up against the LPs.
fn ceiled_admin_portion(fee: u64, admin_share_bps: u64) -> u64 {
    (fee * admin_share_bps).div_ceil(BASIS_POINTS_DIVISOR)
}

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

fn derive_ata(wallet: &Address, mint: &Address) -> Address {
    let (ata, _bump) = Address::find_program_address(
        &[wallet.as_ref(), token_program_id().as_ref(), mint.as_ref()],
        &ata_program_id(),
    );
    ata
}

fn setup() -> (LiteSVM, Address, Keypair) {
    let program_id = swap_example::id();
    let mut svm = anchor_v2_testing::svm();

    let program_bytes = include_bytes!("../../../target/deploy/swap_example.so");
    svm.add_program(program_id, program_bytes).unwrap();

    // `payer` deployed the program, so it is the upgrade authority and the
    // only wallet that can create the config.
    let payer = create_wallet(&mut svm, 100_000_000_000).unwrap();
    set_upgrade_authority(&mut svm, &program_id, &payer.pubkey());
    (svm, program_id, payer)
}

/// Addresshe `ProgramData` account the loader keeps for the program.
fn program_data_address(program_id: &Address) -> Address {
    let loader: Address = "BPFLoaderUpgradeab1e11111111111111111111111"
        .parse()
        .unwrap();
    Address::find_program_address(&[program_id.as_ref()], &loader).0
}

/// LiteSVM deploys programs with no upgrade authority. Addresshis writes
/// `upgrade_authority` into the program's `ProgramData` account, as a real
/// deploy by that wallet would. Addresshe layout is a 4-byte tag, an 8-byte slot, a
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

/// Ensure mint_a < mint_b by pubkey ordering (the program may require this).
fn ordered_mints(svm: &mut LiteSVM, authority: &Keypair, decimals: u8) -> (Address, Address) {
    loop {
        let a = create_token_mint(svm, authority, decimals, None, None).unwrap();
        let b = create_token_mint(svm, authority, decimals, None, None).unwrap();
        if a.as_ref() < b.as_ref() {
            return (a, b);
        }
    }
}

struct TestSetup {
    svm: LiteSVM,
    program_id: Address,
    payer: Keypair,
    /// The config admin, who also opens the pool and is its first LP.
    admin: Keypair,
    config_key: Address,
    mint_a: Address,
    mint_b: Address,
    pool_config_key: Address,
    liquidity_provider_mint: Address,
    pool_a: Address,
    pool_b: Address,
    holder_account_a: Address,
    holder_account_b: Address,
    liquidity_account: Address,
}

/// v2's `#[error_code]` does not log the variant name, so a failed transaction
/// carries only the numeric custom code: the enum discriminant plus anchor's
/// default 6000 offset. Assert on that rather than on a name that is no longer
/// in the logs.
const ANCHOR_ERROR_OFFSET: u32 = 6000;

/// Assert that a transaction failed with the given custom error code. LiteSVM
/// puts the failure, including `Custom(<code>)`, in the error's `Debug`
/// output; `name` only labels the assertion message.
fn assert_custom_error<T, E: std::fmt::Debug>(result: Result<T, E>, code: u32, name: &str) {
    let err = format!("{:?}", result.err().expect("transaction must fail"));
    assert!(
        err.contains(&format!("Custom({code})")),
        "expected {name} (Custom({code})), got: {err}"
    );
}

/// Assert that a transaction failed with the named program error.
fn assert_error_code<T, E: std::fmt::Debug>(result: Result<T, E>, expected: AmmError, name: &str) {
    assert_custom_error(result, expected as u32 + ANCHOR_ERROR_OFFSET, name);
}

/// Everything up to, but not including, the pool: the config, two ordered
/// mints, and the admin's token accounts holding 100 of each token.
fn setup_config_and_mints() -> TestSetup {
    let (mut svm, program_id, payer) = setup();
    let admin = create_wallet(&mut svm, 100_000_000_000).unwrap();

    let decimals: u8 = 6;
    let minted_amount: u64 = 100 * 10u64.pow(decimals as u32);

    let (mint_a, mint_b) = ordered_mints(&mut svm, &admin, decimals);
    let fee: u16 = 500;
    // Uniswap V2's classic 1/6 split: admin keeps ~1/6 of the trading fee,
    // LPs keep ~5/6 (1667 / 10_000 ≈ 0.1667).
    let admin_share_bps: u16 = 1667;

    // Derive the singleton Config PDA (seeds = [b"config"]). One config per
    // deployed program.
    let (config_key, _) = Address::find_program_address(&[b"config"], &program_id);
    let (pool_config_key, _) = Address::find_program_address(
        &[config_key.as_ref(), mint_a.as_ref(), mint_b.as_ref()],
        &program_id,
    );
    let (liquidity_provider_mint, _) = Address::find_program_address(
        &[
            config_key.as_ref(),
            mint_a.as_ref(),
            mint_b.as_ref(),
            b"liquidity",
        ],
        &program_id,
    );

    // The reserves are the associated token accounts of `pool_config`, which
    // owns them and signs every transfer out of them.
    let pool_a = derive_ata(&pool_config_key, &mint_a);
    let pool_b = derive_ata(&pool_config_key, &mint_b);
    let liquidity_account = derive_ata(&admin.pubkey(), &liquidity_provider_mint);

    // Create ATAs for admin and mint tokens
    let holder_account_a =
        create_associated_token_account(&mut svm, &admin.pubkey(), &mint_a, &payer, None).unwrap();
    let holder_account_b =
        create_associated_token_account(&mut svm, &admin.pubkey(), &mint_b, &payer, None).unwrap();

    mint_tokens_to_token_account(
        &mut svm,
        &mint_a,
        &holder_account_a,
        minted_amount,
        &admin,
        None,
    )
    .unwrap();
    mint_tokens_to_token_account(
        &mut svm,
        &mint_b,
        &holder_account_b,
        minted_amount,
        &admin,
        None,
    )
    .unwrap();

    // Create AMM
    let initialize_config_ix = Instruction::new_with_bytes(
        program_id,
        &swap_example::instruction::InitializeConfig {
            fee,
            admin_share_bps,
        }
        .data(),
        swap_example::accounts::InitializeConfigAccountConstraints {
            config: config_key,
            admin: admin.pubkey(),
            payer: payer.pubkey(),
            program_data: program_data_address(&program_id),
            system_program: system_program::ID,
        }
        .to_account_metas(None),
    );
    send_transaction_from_instructions(
        &mut svm,
        vec![initialize_config_ix],
        &[&payer],
        &payer.pubkey(),
        None,
    )
    .unwrap();

    TestSetup {
        svm,
        program_id,
        payer,
        admin,
        config_key,
        mint_a,
        mint_b,
        pool_config_key,
        liquidity_provider_mint,
        pool_a,
        pool_b,
        holder_account_a,
        holder_account_b,
        liquidity_account,
    }
}

/// Helper: build an `initialize_pool` ix in which the admin opens the pool
/// with `amount_a` of token A and `amount_b` of token B.
fn initialize_pool_ix(ts: &TestSetup, amount_a: u64, amount_b: u64) -> Instruction {
    Instruction::new_with_bytes(
        ts.program_id,
        &swap_example::instruction::InitializePool { amount_a, amount_b }.data(),
        swap_example::accounts::InitializePoolAccountConstraints {
            config: ts.config_key,
            pool_config: ts.pool_config_key,
            liquidity_provider_mint: ts.liquidity_provider_mint,
            mint_a: ts.mint_a,
            mint_b: ts.mint_b,
            pool_a: ts.pool_a,
            pool_b: ts.pool_b,
            creator: ts.admin.pubkey(),
            creator_token_a: ts.holder_account_a,
            creator_token_b: ts.holder_account_b,
            liquidity_provider_token: ts.liquidity_account,
            payer: ts.payer.pubkey(),
            token_program: token_program_id(),
            associated_token_program: ata_program_id(),
            system_program: system_program::ID,
        }
        .to_account_metas(None),
    )
}

fn send_initialize_pool(ts: &mut TestSetup, amount_a: u64, amount_b: u64) -> Result<(), String> {
    let ix = initialize_pool_ix(ts, amount_a, amount_b);
    send_transaction_from_instructions(
        &mut ts.svm,
        vec![ix],
        &[&ts.payer, &ts.admin],
        &ts.payer.pubkey(),
        None,
    )
    .map(|_| ())
    .map_err(|e| format!("{e:?}"))
}

/// The config, the mints, and a pool the admin opened with `initial_a` of
/// token A and `initial_b` of token B, so the pool's price is
/// `initial_a : initial_b` and the admin holds
/// `sqrt(initial_a * initial_b) - MINIMUM_LIQUIDITY` LP tokens.
fn setup_pool(initial_a: u64, initial_b: u64) -> TestSetup {
    let mut ts = setup_config_and_mints();
    send_initialize_pool(&mut ts, initial_a, initial_b).expect("open the pool");
    ts
}

#[test]
fn test_initialize_config() {
    let (mut svm, program_id, payer) = setup();
    let fee: u16 = 500;
    let admin_share_bps: u16 = 1667;
    let admin = Keypair::new();

    let (config_key, _) = Address::find_program_address(&[b"config"], &program_id);

    let initialize_config_ix = Instruction::new_with_bytes(
        program_id,
        &swap_example::instruction::InitializeConfig {
            fee,
            admin_share_bps,
        }
        .data(),
        swap_example::accounts::InitializeConfigAccountConstraints {
            config: config_key,
            admin: admin.pubkey(),
            payer: payer.pubkey(),
            program_data: program_data_address(&program_id),
            system_program: system_program::ID,
        }
        .to_account_metas(None),
    );

    send_transaction_from_instructions(
        &mut svm,
        vec![initialize_config_ix],
        &[&payer],
        &payer.pubkey(),
        None,
    )
    .unwrap();

    // Verify the Config account exists
    let config_account = svm
        .get_account(&config_key)
        .expect("Config account should exist");
    assert!(!config_account.data.is_empty());
}

/// Maria (`payer`) deployed the program, so she is its upgrade authority.
/// Before she has created the config, Mallory calls `initialize_config`
/// naming herself admin with a 99.99% fee and a 99.99% admin share. The
/// config can only be created once and every pool uses it, so if the first
/// caller could create it Mallory would collect nearly all of every swap for
/// good. Only the upgrade authority may create it.
#[test]
fn test_only_the_upgrade_authority_creates_the_config() {
    let (mut svm, program_id, maria) = setup();
    let mallory = create_wallet(&mut svm, 100_000_000_000).unwrap();
    let (config_key, _) = Address::find_program_address(&[b"config"], &program_id);

    let initialize_config_instruction = |payer: &Keypair, fee: u16, admin_share_bps: u16| {
        Instruction::new_with_bytes(
            program_id,
            &swap_example::instruction::InitializeConfig {
                fee,
                admin_share_bps,
            }
            .data(),
            swap_example::accounts::InitializeConfigAccountConstraints {
                config: config_key,
                admin: payer.pubkey(),
                payer: payer.pubkey(),
                program_data: program_data_address(&program_id),
                system_program: system_program::ID,
            }
            .to_account_metas(None),
        )
    };

    let result = send_transaction_from_instructions(
        &mut svm,
        vec![initialize_config_instruction(&mallory, 9_999, 9_999)],
        &[&mallory],
        &mallory.pubkey(),
        None,
    );
    assert_error_code(result, AmmError::NotUpgradeAuthority, "NotUpgradeAuthority");
    assert!(
        svm.get_account(&config_key).is_none(),
        "Mallory created the config"
    );

    // Maria creates the config and is recorded as its admin. The admin's
    // address follows the 8-byte discriminator.
    send_transaction_from_instructions(
        &mut svm,
        vec![initialize_config_instruction(&maria, 30, 1_667)],
        &[&maria],
        &maria.pubkey(),
        None,
    )
    .expect("the upgrade authority creates the config");
    let config = svm.get_account(&config_key).expect("config exists");
    assert_eq!(&config.data[8..40], maria.pubkey().as_ref());
}

/// The Token Extensions Program.
fn token_extensions_program_id() -> Address {
    "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb"
        .parse()
        .unwrap()
}

/// Writes a token made with the Token Extensions Program into the test
/// validator and returns its address. With `transfer_fee_basis_points` set,
/// the token has the transfer fee extension charging that fee; with `None` it
/// has no extensions.
///
/// The account is laid out as the token program stores it: the 82-byte base
/// (mint authority, supply, decimals, initialized flag, no freeze authority),
/// padding up to 165 bytes, one account-type byte (1 = mint), then the
/// extension as a 2-byte type (1 = transfer fee config), a 2-byte length (108)
/// and the config: two empty authorities, the withheld amount, and the older
/// and newer fee, each an epoch, a maximum fee and the fee in basis points.
fn add_token_extensions_mint(
    svm: &mut LiteSVM,
    funded_account: &Address,
    mint_authority: &Address,
    decimals: u8,
    transfer_fee_basis_points: Option<u16>,
) -> Address {
    let mut data = Vec::new();
    data.extend_from_slice(&1u32.to_le_bytes());
    data.extend_from_slice(mint_authority.as_ref());
    data.extend_from_slice(&0u64.to_le_bytes());
    data.push(decimals);
    data.push(1);
    data.extend_from_slice(&[0u8; 36]);
    if let Some(basis_points) = transfer_fee_basis_points {
        data.resize(165, 0);
        data.push(1);
        data.extend_from_slice(&1u16.to_le_bytes());
        data.extend_from_slice(&108u16.to_le_bytes());
        data.extend_from_slice(&[0u8; 72]);
        for _ in 0..2 {
            data.extend_from_slice(&0u64.to_le_bytes());
            data.extend_from_slice(&u64::MAX.to_le_bytes());
            data.extend_from_slice(&basis_points.to_le_bytes());
        }
    }
    let mint = Keypair::new().pubkey();
    write_token_extensions_account(svm, funded_account, mint, data);
    mint
}

/// Writes `owner`'s associated token account for a Token Extensions token,
/// holding `amount`, and returns its address. `has_transfer_fee` adds the
/// extension every token account of a transfer fee token carries: account
/// type 2 (token account), then type 2 (transfer fee amount), length 8, and
/// a withheld amount of zero.
fn add_token_extensions_token_account(
    svm: &mut LiteSVM,
    funded_account: &Address,
    mint: &Address,
    owner: &Address,
    amount: u64,
    has_transfer_fee: bool,
) -> Address {
    let mut data = Vec::new();
    data.extend_from_slice(mint.as_ref());
    data.extend_from_slice(owner.as_ref());
    data.extend_from_slice(&amount.to_le_bytes());
    data.extend_from_slice(&[0u8; 36]);
    data.push(1);
    data.extend_from_slice(&[0u8; 56]);
    if has_transfer_fee {
        data.push(2);
        data.extend_from_slice(&2u16.to_le_bytes());
        data.extend_from_slice(&8u16.to_le_bytes());
        data.extend_from_slice(&0u64.to_le_bytes());
    }
    let (token_account, _bump) = Address::find_program_address(
        &[
            owner.as_ref(),
            token_extensions_program_id().as_ref(),
            mint.as_ref(),
        ],
        &ata_program_id(),
    );
    write_token_extensions_account(svm, funded_account, token_account, data);
    token_account
}

/// Stores `data` at `address` as an account the Token Extensions Program
/// owns. `funded_account` is any existing wallet: its account is copied so
/// the new one starts with enough SOL to be rent exempt.
fn write_token_extensions_account(
    svm: &mut LiteSVM,
    funded_account: &Address,
    address: Address,
    data: Vec<u8>,
) {
    let mut account = svm
        .get_account(funded_account)
        .expect("funded account exists");
    account.data = data;
    account.owner = token_extensions_program_id();
    account.executable = false;
    svm.set_account(address, account).unwrap();
}

/// Tries to open a pool for two Token Extensions tokens, the first of which
/// charges `transfer_fee_basis_points` on every transfer when that is set.
/// The creator holds 1,000,000 minor units of each and deposits all of it.
fn open_pool_with_token_extensions_tokens(
    transfer_fee_basis_points: Option<u16>,
) -> (TestSetup, Result<(), String>) {
    let mut ts = setup_config_and_mints();
    let payer = ts.payer.pubkey();
    let admin = ts.admin.pubkey();
    let token_extensions = token_extensions_program_id();

    // `initialize_pool` wants the two tokens in address order, so make both,
    // then put the transfer fee on whichever comes first.
    let amount: u64 = 1_000_000;
    let (mint_a, mint_b) = loop {
        let with_fee =
            add_token_extensions_mint(&mut ts.svm, &payer, &admin, 6, transfer_fee_basis_points);
        let without_fee = add_token_extensions_mint(&mut ts.svm, &payer, &admin, 6, None);
        if with_fee < without_fee {
            break (with_fee, without_fee);
        }
    };
    ts.mint_a = mint_a;
    ts.mint_b = mint_b;
    ts.holder_account_a = add_token_extensions_token_account(
        &mut ts.svm,
        &payer,
        &mint_a,
        &admin,
        amount,
        transfer_fee_basis_points.is_some(),
    );
    ts.holder_account_b =
        add_token_extensions_token_account(&mut ts.svm, &payer, &mint_b, &admin, amount, false);

    let (pool_config_key, _) = Address::find_program_address(
        &[ts.config_key.as_ref(), mint_a.as_ref(), mint_b.as_ref()],
        &ts.program_id,
    );
    let (liquidity_provider_mint, _) = Address::find_program_address(
        &[
            ts.config_key.as_ref(),
            mint_a.as_ref(),
            mint_b.as_ref(),
            b"liquidity",
        ],
        &ts.program_id,
    );
    let token_extensions_ata = |wallet: &Address, mint: &Address| {
        Address::find_program_address(
            &[wallet.as_ref(), token_extensions.as_ref(), mint.as_ref()],
            &ata_program_id(),
        )
        .0
    };
    ts.pool_config_key = pool_config_key;
    ts.liquidity_provider_mint = liquidity_provider_mint;
    ts.pool_a = token_extensions_ata(&pool_config_key, &mint_a);
    ts.pool_b = token_extensions_ata(&pool_config_key, &mint_b);
    ts.liquidity_account = token_extensions_ata(&admin, &liquidity_provider_mint);

    // Same instruction as every other test, with the Token Extensions Program
    // in place of the Classic Token Program.
    let mut instruction = initialize_pool_ix(&ts, amount, amount);
    for account in instruction.accounts.iter_mut() {
        if account.pubkey == token_program_id() {
            account.pubkey = token_extensions;
        }
    }
    let result = send_transaction_from_instructions(
        &mut ts.svm,
        vec![instruction],
        &[&ts.payer, &ts.admin],
        &ts.payer.pubkey(),
        None,
    )
    .map(|_| ())
    .map_err(|error| format!("{error:?}"));
    (ts, result)
}

/// A token with the transfer fee extension keeps part of every transfer, so a
/// reserve would receive less than the pool records. With a 1% fee, a deposit
/// of 1,000,000 minor units would put 990,000 in the reserve while the LP
/// tokens are minted for 1,000,000, and every swap out of that reserve would
/// pay the trader less than the pool's price says. The pool refuses the
/// token when it is opened.
#[test]
fn test_initialize_pool_refuses_a_token_with_a_transfer_fee() {
    let (ts, result) = open_pool_with_token_extensions_tokens(Some(100));
    assert_error_code(
        result,
        AmmError::TransferFeeNotSupported,
        "TransferFeeNotSupported",
    );
    assert!(
        ts.svm.get_account(&ts.pool_config_key).is_none(),
        "the pool was created"
    );
    assert_eq!(
        get_token_account_balance(&ts.svm, &ts.holder_account_a).unwrap(),
        1_000_000,
        "the creator's tokens did not move"
    );
}

/// A Token Extensions token without the transfer fee extension is accepted:
/// the reserves receive what the creator sent.
#[test]
fn test_initialize_pool_accepts_token_extensions_tokens_without_a_transfer_fee() {
    let (ts, result) = open_pool_with_token_extensions_tokens(None);
    result.expect("a pool opens for Token Extensions tokens with no transfer fee");
    assert_eq!(
        get_token_account_balance(&ts.svm, &ts.pool_a).unwrap(),
        1_000_000
    );
    assert_eq!(
        get_token_account_balance(&ts.svm, &ts.pool_b).unwrap(),
        1_000_000
    );
}

/// The pool config account is the authority for everything the pool holds:
/// it owns both reserves and is the LP mint's mint authority, so it alone
/// signs the transfers out of the reserves and the LP mint/burn CPIs.
#[test]
fn test_pool_config_owns_reserves_and_lp_mint() {
    let ts = setup_pool(4_000_000, 1_000_000);
    let expected: &[u8] = ts.pool_config_key.as_ref();

    // SPL token account layout: mint (32 bytes), then owner (32 bytes).
    for reserve in [&ts.pool_a, &ts.pool_b] {
        let account = ts.svm.get_account(reserve).expect("reserve should exist");
        assert_eq!(
            &account.data[32..64],
            expected,
            "reserve owner should be pool_config"
        );
    }

    // SPL mint layout: COption<Address> mint_authority = 4-byte tag (1 = Some)
    // followed by the 32-byte pubkey.
    let mint = ts
        .svm
        .get_account(&ts.liquidity_provider_mint)
        .expect("LP mint should exist");
    assert_eq!(
        &mint.data[0..4],
        &[1, 0, 0, 0],
        "LP mint should have a mint authority"
    );
    assert_eq!(
        &mint.data[4..36],
        expected,
        "LP mint authority should be pool_config"
    );
}

/// `initialize_pool` creates the pool and takes the creator's deposit in the
/// same instruction: the reserves hold the two amounts, the creator holds
/// `sqrt(amount_a * amount_b) - MINIMUM_LIQUIDITY` LP tokens, and the LP
/// mint's supply is that same number, because the withheld floor is never
/// minted to anyone.
#[test]
fn test_initialize_pool_takes_first_deposit() {
    let mut ts = setup_config_and_mints();
    let holder_a_before = get_token_account_balance(&ts.svm, &ts.holder_account_a).unwrap();
    let holder_b_before = get_token_account_balance(&ts.svm, &ts.holder_account_b).unwrap();

    send_initialize_pool(&mut ts, 4_000_000, 1_000_000).expect("open the pool");

    assert_eq!(
        get_token_account_balance(&ts.svm, &ts.pool_a).unwrap(),
        4_000_000
    );
    assert_eq!(
        get_token_account_balance(&ts.svm, &ts.pool_b).unwrap(),
        1_000_000
    );
    assert_eq!(
        holder_a_before - get_token_account_balance(&ts.svm, &ts.holder_account_a).unwrap(),
        4_000_000
    );
    assert_eq!(
        holder_b_before - get_token_account_balance(&ts.svm, &ts.holder_account_b).unwrap(),
        1_000_000
    );
    // sqrt(4_000_000 * 1_000_000) = 2_000_000, minus the 100 floor.
    assert_eq!(
        get_token_account_balance(&ts.svm, &ts.liquidity_account).unwrap(),
        2_000_000 - MINIMUM_LIQUIDITY
    );
    // SPL mint layout: 4-byte COption tag + 32-byte authority, then the
    // u64 supply at byte 36.
    let lp_mint = ts.svm.get_account(&ts.liquidity_provider_mint).unwrap();
    let lp_supply = u64::from_le_bytes(lp_mint.data[36..44].try_into().unwrap());
    assert_eq!(lp_supply, 2_000_000 - MINIMUM_LIQUIDITY);
}

/// A pool cannot open empty on either side: the first deposit sets the
/// price, and a zero reserve has none. Nothing is created when the
/// instruction fails.
#[test]
fn test_initialize_pool_rejects_zero_amount_a() {
    let mut ts = setup_config_and_mints();
    assert_error_code(
        send_initialize_pool(&mut ts, 0, 1_000_000),
        AmmError::EmptyInitialDeposit,
        "EmptyInitialDeposit",
    );
    assert!(ts.svm.get_account(&ts.pool_config_key).is_none());
}

#[test]
fn test_initialize_pool_rejects_zero_amount_b() {
    let mut ts = setup_config_and_mints();
    assert_error_code(
        send_initialize_pool(&mut ts, 4_000_000, 0),
        AmmError::EmptyInitialDeposit,
        "EmptyInitialDeposit",
    );
    assert!(ts.svm.get_account(&ts.pool_config_key).is_none());
}

/// A liquidity provider other than the admin: a funded wallet with token
/// accounts for both mints and the address of its (not yet created) LP token
/// account.
struct Depositor {
    wallet: Keypair,
    token_a: Address,
    token_b: Address,
    lp_token: Address,
}

/// Helper: create a wallet holding `amount_a` of token A and `amount_b` of
/// token B.
fn fund_depositor(ts: &mut TestSetup, amount_a: u64, amount_b: u64) -> Depositor {
    let wallet = create_wallet(&mut ts.svm, 10_000_000_000).unwrap();
    let token_a =
        create_associated_token_account(&mut ts.svm, &wallet.pubkey(), &ts.mint_a, &ts.payer, None)
            .unwrap();
    let token_b =
        create_associated_token_account(&mut ts.svm, &wallet.pubkey(), &ts.mint_b, &ts.payer, None)
            .unwrap();
    mint_tokens_to_token_account(&mut ts.svm, &ts.mint_a, &token_a, amount_a, &ts.admin, None)
        .unwrap();
    mint_tokens_to_token_account(&mut ts.svm, &ts.mint_b, &token_b, amount_b, &ts.admin, None)
        .unwrap();
    let lp_token = derive_ata(&wallet.pubkey(), &ts.liquidity_provider_mint);
    Depositor {
        wallet,
        token_a,
        token_b,
        lp_token,
    }
}

/// Helper: `deposit_liquidity` of up to `amount_a` and `amount_b` by a
/// depositor other than the admin, with no LP floor.
fn send_deposit_from(
    ts: &mut TestSetup,
    depositor: &Depositor,
    amount_a: u64,
    amount_b: u64,
) -> Result<(), String> {
    let ix = Instruction::new_with_bytes(
        ts.program_id,
        &swap_example::instruction::DepositLiquidity {
            amount_a,
            amount_b,
            minimum_lp_tokens_out: 0,
        }
        .data(),
        swap_example::accounts::DepositLiquidityAccountConstraints {
            pool_config: ts.pool_config_key,
            depositor: depositor.wallet.pubkey(),
            liquidity_provider_mint: ts.liquidity_provider_mint,
            mint_a: ts.mint_a,
            mint_b: ts.mint_b,
            pool_a: ts.pool_a,
            pool_b: ts.pool_b,
            liquidity_provider_token: depositor.lp_token,
            token_a: depositor.token_a,
            token_b: depositor.token_b,
            payer: ts.payer.pubkey(),
            token_program: token_program_id(),
            associated_token_program: ata_program_id(),
            system_program: system_program::ID,
        }
        .to_account_metas(None),
    );
    send_transaction_from_instructions(
        &mut ts.svm,
        vec![ix],
        &[&ts.payer, &depositor.wallet],
        &ts.payer.pubkey(),
        None,
    )
    .map(|_| ())
    .map_err(|e| format!("{e:?}"))
}

/// The front-run. Maria (the admin) opens an ACME/USDC pool with 400 ACME
/// and 900 USDC, a price of 2.25 USDC per ACME, in one `initialize_pool`
/// call; the pool is created, funded and priced before anyone else can
/// touch it. Mallory then calls `deposit_liquidity` at once with a hostile
/// ratio, 400 ACME and 100 USDC (0.25 USDC per ACME). Her deposit is clamped
/// to Maria's ratio: her 100 USDC binds, only 44.444444 of her 400 ACME is
/// taken, and the pool still prices at 2.25 afterwards. The last part of the
/// test checks the refusal in code: a `deposit_liquidity` against a pool whose
/// effective reserves are zero fails with `EmptyPoolReserve`, so no
/// instruction lets a pool with no reserves take a depositor's ratio as its
/// price. (`initialize_pool` is the only instruction that creates a pool, and
/// `test_initialize_pool_rejects_zero_amount_a` / `_b` show it refuses a
/// zero side.)
#[test]
fn test_pool_creation_cannot_be_front_run() {
    let one: u64 = 10u64.pow(6); // both mints have 6 decimals
    let mut ts = setup_config_and_mints();
    // Maria is the admin. The setup gives her 100 of each token; top her up
    // to the 400 ACME (token A) and 900 USDC (token B) she opens with.
    mint_tokens_to_token_account(
        &mut ts.svm,
        &ts.mint_a,
        &ts.holder_account_a,
        300 * one,
        &ts.admin,
        None,
    )
    .unwrap();
    mint_tokens_to_token_account(
        &mut ts.svm,
        &ts.mint_b,
        &ts.holder_account_b,
        800 * one,
        &ts.admin,
        None,
    )
    .unwrap();
    send_initialize_pool(&mut ts, 400 * one, 900 * one).expect("Maria opens the pool");
    assert_eq!(
        get_token_account_balance(&ts.svm, &ts.pool_a).unwrap(),
        400 * one
    );
    assert_eq!(
        get_token_account_balance(&ts.svm, &ts.pool_b).unwrap(),
        900 * one
    );

    let mallory = fund_depositor(&mut ts, 400 * one, 100 * one);
    send_deposit_from(&mut ts, &mallory, 400 * one, 100 * one)
        .expect("a deposit at the wrong ratio is clamped, not refused");

    // 400 ACME would need 900 USDC at Maria's price, more than Mallory
    // offered, so her 100 USDC binds: 100 * 400 / 900 = 44.444444 ACME.
    let acme_taken = 400 * one - get_token_account_balance(&ts.svm, &mallory.token_a).unwrap();
    let usdc_taken = 100 * one - get_token_account_balance(&ts.svm, &mallory.token_b).unwrap();
    assert_eq!(acme_taken, 44_444_444);
    assert_eq!(usdc_taken, 100 * one);
    let pool_a = get_token_account_balance(&ts.svm, &ts.pool_a).unwrap();
    let pool_b = get_token_account_balance(&ts.svm, &ts.pool_b).unwrap();
    assert_eq!(pool_a, 444_444_444);
    assert_eq!(pool_b, 1_000 * one);
    // The price is still 2.25 USDC per ACME, to the cent.
    let price_in_cents = (pool_b as u128) * 100 / (pool_a as u128);
    assert_eq!(price_in_cents, 225);
    // Mallory is minted her share and nothing more: the LP supply is
    // sqrt(400 * 900) = 600 (floor included), and 100 USDC is a ninth of
    // the 900 in the pool, so min(44.444444 * 600 / 400, 100 * 600 / 900)
    // = 66.666666 LP tokens.
    assert_eq!(
        get_token_account_balance(&ts.svm, &mallory.lp_token).unwrap(),
        66_666_666
    );

    // The pool can never be in this state through the program, so put it
    // there by hand: zero the token-A reserve's balance (an SPL token
    // account; the `amount` is the u64 at bytes 64..72) and show the handler
    // refuses to price a pool with an empty reserve.
    let mut reserve = ts.svm.get_account(&ts.pool_a).unwrap();
    reserve.data[64..72].copy_from_slice(&0u64.to_le_bytes());
    ts.svm.set_account(ts.pool_a, reserve).unwrap();
    // The balance check runs first, so give Mallory the USDC she offers
    // (a new blockhash, or this mint is byte-identical to the one in
    // `fund_depositor` and litesvm rejects it as already processed).
    ts.svm.expire_blockhash();
    mint_tokens_to_token_account(
        &mut ts.svm,
        &ts.mint_b,
        &mallory.token_b,
        100 * one,
        &ts.admin,
        None,
    )
    .unwrap();
    assert_error_code(
        send_deposit_from(&mut ts, &mallory, 300 * one, 100 * one),
        AmmError::EmptyPoolReserve,
        "EmptyPoolReserve",
    );
}

#[test]
fn test_swap_a_to_b() {
    let mut ts = setup_pool(4_000_000, 1_000_000);

    // Get balances before swap
    let before_b = get_token_account_balance(&ts.svm, &ts.holder_account_b).unwrap();

    // Swap 1M of token A for token B
    let swap_ix = Instruction::new_with_bytes(
        ts.program_id,
        &swap_example::instruction::SwapTokens {
            input_is_token_a: true,
            input_amount: 1_000_000,
            min_output_amount: 100,
        }
        .data(),
        swap_example::accounts::SwapTokensAccountConstraints {
            config: ts.config_key,
            pool_config: ts.pool_config_key,
            trader: ts.admin.pubkey(),
            mint_a: ts.mint_a,
            mint_b: ts.mint_b,
            pool_a: ts.pool_a,
            pool_b: ts.pool_b,
            token_a: ts.holder_account_a,
            token_b: ts.holder_account_b,
            payer: ts.payer.pubkey(),
            token_program: token_program_id(),
            associated_token_program: ata_program_id(),
            system_program: system_program::ID,
        }
        .to_account_metas(None),
    );
    send_transaction_from_instructions(
        &mut ts.svm,
        vec![swap_ix],
        &[&ts.payer, &ts.admin],
        &ts.payer.pubkey(),
        None,
    )
    .unwrap();

    // After swap, token B balance should have increased
    let after_b = get_token_account_balance(&ts.svm, &ts.holder_account_b).unwrap();
    assert!(
        after_b > before_b,
        "Token B balance should increase after swap A->B"
    );
}

#[test]
fn test_withdraw_liquidity() {
    let mut ts = setup_pool(4_000_000, 4_000_000);

    // Get liquidity token balance
    let liq_amount = get_token_account_balance(&ts.svm, &ts.liquidity_account).unwrap();
    assert!(liq_amount > 0);

    // Withdraw all liquidity
    let withdraw_ix = Instruction::new_with_bytes(
        ts.program_id,
        &swap_example::instruction::WithdrawLiquidity {
            amount: liq_amount,
            // 0 = no slippage floor for this baseline test
            minimum_token_a_out: 0,
            minimum_token_b_out: 0,
        }
        .data(),
        swap_example::accounts::WithdrawLiquidityAccountConstraints {
            config: ts.config_key,
            pool_config: ts.pool_config_key,
            withdrawer: ts.admin.pubkey(),
            liquidity_provider_mint: ts.liquidity_provider_mint,
            mint_a: ts.mint_a,
            mint_b: ts.mint_b,
            pool_a: ts.pool_a,
            pool_b: ts.pool_b,
            liquidity_provider_token: ts.liquidity_account,
            token_a: ts.holder_account_a,
            token_b: ts.holder_account_b,
            payer: ts.payer.pubkey(),
            token_program: token_program_id(),
            associated_token_program: ata_program_id(),
            system_program: system_program::ID,
        }
        .to_account_metas(None),
    );
    send_transaction_from_instructions(
        &mut ts.svm,
        vec![withdraw_ix],
        &[&ts.payer, &ts.admin],
        &ts.payer.pubkey(),
        None,
    )
    .unwrap();

    // Liquidity balance should be 0
    let liq_amount = get_token_account_balance(&ts.svm, &ts.liquidity_account).unwrap();
    assert_eq!(liq_amount, 0, "Liquidity should be fully withdrawn");
}

/// Helper: build a `claim_admin_fees` instruction for the standard setup.
fn claim_admin_fees_ix(ts: &TestSetup) -> Instruction {
    Instruction::new_with_bytes(
        ts.program_id,
        &swap_example::instruction::ClaimAdminFees {}.data(),
        swap_example::accounts::ClaimAdminFeesAccountConstraints {
            config: ts.config_key,
            pool_config: ts.pool_config_key,
            mint_a: ts.mint_a,
            mint_b: ts.mint_b,
            pool_a: ts.pool_a,
            pool_b: ts.pool_b,
            admin: ts.admin.pubkey(),
            admin_token_a: ts.holder_account_a,
            admin_token_b: ts.holder_account_b,
            token_program: token_program_id(),
        }
        .to_account_metas(None),
    )
}

/// Helper: do an A->B swap of `input_amount` on the standard setup.
fn swap_a_to_b(ts: &mut TestSetup, input_amount: u64) {
    let swap_ix = Instruction::new_with_bytes(
        ts.program_id,
        &swap_example::instruction::SwapTokens {
            input_is_token_a: true,
            input_amount,
            min_output_amount: 1,
        }
        .data(),
        swap_example::accounts::SwapTokensAccountConstraints {
            config: ts.config_key,
            pool_config: ts.pool_config_key,
            trader: ts.admin.pubkey(),
            mint_a: ts.mint_a,
            mint_b: ts.mint_b,
            pool_a: ts.pool_a,
            pool_b: ts.pool_b,
            token_a: ts.holder_account_a,
            token_b: ts.holder_account_b,
            payer: ts.payer.pubkey(),
            token_program: token_program_id(),
            associated_token_program: ata_program_id(),
            system_program: system_program::ID,
        }
        .to_account_metas(None),
    );
    send_transaction_from_instructions(
        &mut ts.svm,
        vec![swap_ix],
        &[&ts.payer, &ts.admin],
        &ts.payer.pubkey(),
        None,
    )
    .unwrap();
}

#[test]
fn test_claim_admin_fees() {
    let mut ts = setup_pool(4_000_000, 1_000_000);
    // fee = 500 bps (5%), admin_share_bps = 1667 (~1/6).
    // Per the swap: fee_amount = ceil(input * 500 / 10_000)
    //               admin_portion = ceil(fee_amount * 1667 / 10_000)
    // Swap input is on the A side, so admin's claim accumulates in mint A.
    // 1_000_000 in: a 50_000 fee, of which 50_000 * 1667 / 10_000 = 8_335
    // exactly is the admin's.
    let swap_in = 1_000_000u64;
    swap_a_to_b(&mut ts, swap_in);

    let fee_amount = ceiled_fee(swap_in, 500);
    let expected_admin_a = ceiled_admin_portion(fee_amount, 1667);
    assert_eq!(expected_admin_a, 8_335);

    // ---- Phase 1: first claim transfers the accumulated A-side fees ----
    let admin_balance_a_before = get_token_account_balance(&ts.svm, &ts.holder_account_a).unwrap();
    let admin_balance_b_before = get_token_account_balance(&ts.svm, &ts.holder_account_b).unwrap();

    let claim_ix_first = claim_admin_fees_ix(&ts);
    send_transaction_from_instructions(
        &mut ts.svm,
        vec![claim_ix_first],
        &[&ts.payer, &ts.admin],
        &ts.payer.pubkey(),
        None,
    )
    .unwrap();

    let admin_balance_a_after = get_token_account_balance(&ts.svm, &ts.holder_account_a).unwrap();
    let admin_balance_b_after = get_token_account_balance(&ts.svm, &ts.holder_account_b).unwrap();

    assert_eq!(
        admin_balance_a_after - admin_balance_a_before,
        expected_admin_a,
        "admin should receive the accumulated A-side fee"
    );
    // No swap on the B side, so no B-side fees were owed.
    assert_eq!(
        admin_balance_b_after, admin_balance_b_before,
        "admin should receive zero B-side fees (no B-input swaps happened)"
    );

    // ---- Phase 2: swap more, claim again, verify the new fee is paid ----
    // This proves the accumulators were truly reset (not just zeroed in
    // memory): a fresh swap accrues new fees from a clean baseline, and the
    // next claim transfers exactly that new amount.
    // 500_000 in: a 25_000 fee, of which 25_000 * 1667 / 10_000 = 4_167.5
    // is the admin's, rounded up to 4_168 against the LPs.
    let swap_in_2 = 500_000u64;
    swap_a_to_b(&mut ts, swap_in_2);
    let fee_amount_2 = ceiled_fee(swap_in_2, 500);
    let expected_admin_a_2 = ceiled_admin_portion(fee_amount_2, 1667);
    assert_eq!(expected_admin_a_2, 4_168);

    let balance_a_pre_claim_2 = get_token_account_balance(&ts.svm, &ts.holder_account_a).unwrap();

    // Bump the blockhash so this claim-ix tx isn't byte-identical to the
    // earlier one (same accounts + same payload → same signature →
    // `AlreadyProcessed` in litesvm).
    ts.svm.expire_blockhash();
    let claim_ix_second = claim_admin_fees_ix(&ts);
    send_transaction_from_instructions(
        &mut ts.svm,
        vec![claim_ix_second],
        &[&ts.payer, &ts.admin],
        &ts.payer.pubkey(),
        None,
    )
    .unwrap();

    let balance_a_post_claim_2 = get_token_account_balance(&ts.svm, &ts.holder_account_a).unwrap();
    assert_eq!(
        balance_a_post_claim_2 - balance_a_pre_claim_2,
        expected_admin_a_2,
        "second claim should transfer only the fees from the second swap"
    );

    // ---- Phase 3: third claim with zero owed reverts with NothingToClaim ----
    // Bump the blockhash so this tx isn't byte-identical to the previous
    // claim - otherwise litesvm short-circuits with `AlreadyProcessed`
    // before the program even runs and we'd never see our error.
    ts.svm.expire_blockhash();
    let claim_ix_again = Instruction::new_with_bytes(
        ts.program_id,
        &swap_example::instruction::ClaimAdminFees {}.data(),
        swap_example::accounts::ClaimAdminFeesAccountConstraints {
            config: ts.config_key,
            pool_config: ts.pool_config_key,
            mint_a: ts.mint_a,
            mint_b: ts.mint_b,
            pool_a: ts.pool_a,
            pool_b: ts.pool_b,
            admin: ts.admin.pubkey(),
            admin_token_a: ts.holder_account_a,
            admin_token_b: ts.holder_account_b,
            token_program: token_program_id(),
        }
        .to_account_metas(None),
    );
    let balance_a_before_third_claim =
        get_token_account_balance(&ts.svm, &ts.holder_account_a).unwrap();
    let result = send_transaction_from_instructions(
        &mut ts.svm,
        vec![claim_ix_again],
        &[&ts.payer, &ts.admin],
        &ts.payer.pubkey(),
        None,
    );
    assert_error_code(result, AmmError::NothingToClaim, "NothingToClaim");

    // Balance unchanged - the revert rolled back any partial state.
    let balance_a_after_third_claim =
        get_token_account_balance(&ts.svm, &ts.holder_account_a).unwrap();
    assert_eq!(
        balance_a_after_third_claim, balance_a_before_third_claim,
        "failed claim must not move tokens"
    );
}

#[test]
fn test_claim_admin_fees_rejects_non_admin() {
    let mut ts = setup_pool(4_000_000, 1_000_000);
    // Need at least one swap so the program has a reason to reach the claim
    // handler (not strictly required, but matches the realistic flow).
    swap_a_to_b(&mut ts, 1_000_000);

    // Create a non-admin actor with their own ATAs and try to claim.
    let attacker = create_wallet(&mut ts.svm, 100_000_000_000).unwrap();
    let attacker_token_a = create_associated_token_account(
        &mut ts.svm,
        &attacker.pubkey(),
        &ts.mint_a,
        &ts.payer,
        None,
    )
    .unwrap();
    let attacker_token_b = create_associated_token_account(
        &mut ts.svm,
        &attacker.pubkey(),
        &ts.mint_b,
        &ts.payer,
        None,
    )
    .unwrap();

    let claim_ix = Instruction::new_with_bytes(
        ts.program_id,
        &swap_example::instruction::ClaimAdminFees {}.data(),
        swap_example::accounts::ClaimAdminFeesAccountConstraints {
            config: ts.config_key,
            pool_config: ts.pool_config_key,
            mint_a: ts.mint_a,
            mint_b: ts.mint_b,
            pool_a: ts.pool_a,
            pool_b: ts.pool_b,
            admin: attacker.pubkey(),
            admin_token_a: attacker_token_a,
            admin_token_b: attacker_token_b,
            token_program: token_program_id(),
        }
        .to_account_metas(None),
    );

    // Should fail because the signer (attacker) does not match Config.admin
    // (enforced by Anchor's `address = config.admin` constraint).
    let result = send_transaction_from_instructions(
        &mut ts.svm,
        vec![claim_ix],
        &[&ts.payer, &attacker],
        &ts.payer.pubkey(),
        None,
    );
    assert_custom_error(result, 2012, "ConstraintAddress");
}

/// Helper: issue a `deposit_liquidity` ix with the given amounts. Lets a test
/// fund the pool to any state without copy-pasting the full account list.
fn deposit_ix(ts: &TestSetup, amount_a: u64, amount_b: u64) -> Instruction {
    Instruction::new_with_bytes(
        ts.program_id,
        &swap_example::instruction::DepositLiquidity {
            amount_a,
            amount_b,
            // 0 = no slippage floor; slippage-specific tests build their
            // own ix with a non-zero floor.
            minimum_lp_tokens_out: 0,
        }
        .data(),
        swap_example::accounts::DepositLiquidityAccountConstraints {
            pool_config: ts.pool_config_key,
            depositor: ts.admin.pubkey(),
            liquidity_provider_mint: ts.liquidity_provider_mint,
            mint_a: ts.mint_a,
            mint_b: ts.mint_b,
            pool_a: ts.pool_a,
            pool_b: ts.pool_b,
            liquidity_provider_token: ts.liquidity_account,
            token_a: ts.holder_account_a,
            token_b: ts.holder_account_b,
            payer: ts.payer.pubkey(),
            token_program: token_program_id(),
            associated_token_program: ata_program_id(),
            system_program: system_program::ID,
        }
        .to_account_metas(None),
    )
}

/// Wrap `send_transaction_from_instructions` so tests can call `?` /
/// `.expect()` on a deposit without re-stating the boilerplate. We don't
/// care about the success payload (`Ok` only signals "tx landed"), and the
/// concrete error type is `solana_kite::SolanaKiteError`. Returning a
/// `Result<(), String>` keeps tests insulated from the kite crate's error
/// type - they just need success/failure plus a message for `.expect()`.
fn send_deposit(ts: &mut TestSetup, amount_a: u64, amount_b: u64) -> Result<(), String> {
    let ix = deposit_ix(ts, amount_a, amount_b);
    send_transaction_from_instructions(
        &mut ts.svm,
        vec![ix],
        &[&ts.payer, &ts.admin],
        &ts.payer.pubkey(),
        None,
    )
    .map(|_| ())
    .map_err(|e| format!("{e:?}"))
}

/// Test A: deposit into an already-funded pool at the *exact* current ratio
/// succeeds and both sides are pulled in full. Verifies the clamp leaves
/// matching amounts unchanged and that LP tokens are minted.
#[test]
fn test_deposit_into_funded_pool_at_correct_ratio() {
    let mut ts = setup_pool(4_000_000, 1_000_000);

    // The pool opened at a 4:1 ratio.

    let pool_a_before = get_token_account_balance(&ts.svm, &ts.pool_a).unwrap();
    let pool_b_before = get_token_account_balance(&ts.svm, &ts.pool_b).unwrap();
    let lp_before = get_token_account_balance(&ts.svm, &ts.liquidity_account).unwrap();

    // Second deposit at the same 4:1 ratio. Neither side should be clamped.
    send_deposit(&mut ts, 8_000_000, 2_000_000).expect("ratio-matched deposit");

    let pool_a_after = get_token_account_balance(&ts.svm, &ts.pool_a).unwrap();
    let pool_b_after = get_token_account_balance(&ts.svm, &ts.pool_b).unwrap();
    let lp_after = get_token_account_balance(&ts.svm, &ts.liquidity_account).unwrap();

    assert_eq!(
        pool_a_after - pool_a_before,
        8_000_000,
        "pool_a should grow by the full requested amount_a"
    );
    assert_eq!(
        pool_b_after - pool_b_before,
        2_000_000,
        "pool_b should grow by the full requested amount_b"
    );
    assert!(
        lp_after > lp_before,
        "LP tokens should be minted to depositor"
    );
}

/// Test B: depositor offers more token B than the ratio needs. `amount_b`
/// should be clamped down; `amount_a` should be used in full.
#[test]
fn test_deposit_clamps_excess_amount_b() {
    let mut ts = setup_pool(4_000_000, 1_000_000);

    let pool_a_before = get_token_account_balance(&ts.svm, &ts.pool_a).unwrap();
    let pool_b_before = get_token_account_balance(&ts.svm, &ts.pool_b).unwrap();
    let holder_a_before = get_token_account_balance(&ts.svm, &ts.holder_account_a).unwrap();
    let holder_b_before = get_token_account_balance(&ts.svm, &ts.holder_account_b).unwrap();

    // Caller wants 8M A : 3M B, but at 4:1 only 2M B is needed for 8M A.
    // amount_b should clamp from 3M → 2M.
    send_deposit(&mut ts, 8_000_000, 3_000_000).expect("excess-b deposit");

    let pool_a_after = get_token_account_balance(&ts.svm, &ts.pool_a).unwrap();
    let pool_b_after = get_token_account_balance(&ts.svm, &ts.pool_b).unwrap();
    let holder_a_after = get_token_account_balance(&ts.svm, &ts.holder_account_a).unwrap();
    let holder_b_after = get_token_account_balance(&ts.svm, &ts.holder_account_b).unwrap();

    assert_eq!(
        pool_a_after - pool_a_before,
        8_000_000,
        "amount_a should be used in full"
    );
    assert_eq!(
        pool_b_after - pool_b_before,
        2_000_000,
        "amount_b should clamp down to 2M (the ratio-matched amount)"
    );
    // Cross-check via the depositor's balance: only the clamped amount left
    // their wallet.
    assert_eq!(holder_a_before - holder_a_after, 8_000_000);
    assert_eq!(holder_b_before - holder_b_after, 2_000_000);
}

/// Test C: depositor offers more token A than the ratio can absorb. `amount_a`
/// should be clamped down; `amount_b` should be used in full.
#[test]
fn test_deposit_clamps_excess_amount_a() {
    let mut ts = setup_pool(4_000_000, 1_000_000);

    let pool_a_before = get_token_account_balance(&ts.svm, &ts.pool_a).unwrap();
    let pool_b_before = get_token_account_balance(&ts.svm, &ts.pool_b).unwrap();

    // Caller wants 12M A : 2M B, but at 4:1 only 8M A is needed for 2M B.
    // amount_a should clamp from 12M → 8M.
    send_deposit(&mut ts, 12_000_000, 2_000_000).expect("excess-a deposit");

    let pool_a_after = get_token_account_balance(&ts.svm, &ts.pool_a).unwrap();
    let pool_b_after = get_token_account_balance(&ts.svm, &ts.pool_b).unwrap();

    assert_eq!(
        pool_a_after - pool_a_before,
        8_000_000,
        "amount_a should clamp down to 8M (the ratio-matched amount)"
    );
    assert_eq!(
        pool_b_after - pool_b_before,
        2_000_000,
        "amount_b should be used in full"
    );
}

/// Test D: end-to-end. A swap shifts the pool away from its seeded ratio; a
/// subsequent deposit must use the *new, shifted* effective ratio (not the
/// raw vault ratio, which includes admin fees). Proves the
/// effective-reserves subtraction works under real swap fees.
#[test]
fn test_deposit_after_swap_uses_shifted_effective_ratio() {
    let mut ts = setup_pool(10_000_000, 10_000_000);

    // Opened at 1:1 so the post-swap ratio is dramatic and easy to
    // sanity-check.
    // Swap 1M of A in. With fee = 500 bps and admin_share = 1667 bps, both
    // rounded up (exact here):
    //   fee_amount = 50_000
    //   admin_portion = 50_000 * 1667 / 10_000 = 8_335 (accrues on side A)
    //   taxed_input = 950_000
    // Effective reserves pre-swap: (10M, 10M). Output b = 950_000 * 10M /
    //   (10M + 950_000) ≈ 867_579 (u128 integer division, exact value
    //   depends on the floor).
    // Post-swap raw vault: pool_a ≈ 11M, pool_b ≈ 9.13M.
    // Effective (LP) reserves: pool_a - 8_335, pool_b unchanged.
    let swap_in = 1_000_000u64;
    let swap_ix = Instruction::new_with_bytes(
        ts.program_id,
        &swap_example::instruction::SwapTokens {
            input_is_token_a: true,
            input_amount: swap_in,
            min_output_amount: 1,
        }
        .data(),
        swap_example::accounts::SwapTokensAccountConstraints {
            config: ts.config_key,
            pool_config: ts.pool_config_key,
            trader: ts.admin.pubkey(),
            mint_a: ts.mint_a,
            mint_b: ts.mint_b,
            pool_a: ts.pool_a,
            pool_b: ts.pool_b,
            token_a: ts.holder_account_a,
            token_b: ts.holder_account_b,
            payer: ts.payer.pubkey(),
            token_program: token_program_id(),
            associated_token_program: ata_program_id(),
            system_program: system_program::ID,
        }
        .to_account_metas(None),
    );
    send_transaction_from_instructions(
        &mut ts.svm,
        vec![swap_ix],
        &[&ts.payer, &ts.admin],
        &ts.payer.pubkey(),
        None,
    )
    .expect("swap a→b");

    let pool_a_after_swap = get_token_account_balance(&ts.svm, &ts.pool_a).unwrap();
    let pool_b_after_swap = get_token_account_balance(&ts.svm, &ts.pool_b).unwrap();
    let admin_owed_a: u64 = {
        let account = ts.svm.get_account(&ts.pool_config_key).unwrap();
        // PoolConfig layout: 8-byte anchor discriminator, then Address config
        // (32), Address mint_a (32), Address mint_b (32), u64
        // admin_fees_owed_a (8), u64 admin_fees_owed_b (8), u8 bump.
        let start = 8 + 32 * 3;
        u64::from_le_bytes(account.data[start..start + 8].try_into().unwrap())
    };
    assert!(admin_owed_a > 0, "swap should have accrued admin fees on A");
    let effective_pool_a = pool_a_after_swap - admin_owed_a;
    let effective_pool_b = pool_b_after_swap;
    // Sanity: pool moved meaningfully off 1:1.
    assert!(
        effective_pool_a > effective_pool_b,
        "after A→B swap, effective A side should be larger"
    );

    // Now deposit using the *effective* ratio. We'll deposit at exactly that
    // ratio so both sides should be pulled in full. Pick a base of 1M on the
    // B side and compute the matching A side from effective reserves.
    let deposit_b = 1_000_000u64;
    let deposit_a =
        ((deposit_b as u128) * (effective_pool_a as u128) / (effective_pool_b as u128)) as u64;

    let holder_a_before = get_token_account_balance(&ts.svm, &ts.holder_account_a).unwrap();
    let holder_b_before = get_token_account_balance(&ts.svm, &ts.holder_account_b).unwrap();

    // Give the depositor a small headroom on A so the clamp logic has the
    // option to consume the full deposit_a. (We expect deposit_a to be fully
    // used because it matches the effective ratio.)
    send_deposit(&mut ts, deposit_a + 10, deposit_b).expect("post-swap deposit");

    let holder_a_after = get_token_account_balance(&ts.svm, &ts.holder_account_a).unwrap();
    let holder_b_after = get_token_account_balance(&ts.svm, &ts.holder_account_b).unwrap();

    // The contract should have pulled exactly deposit_a (or deposit_a ± 1
    // minor unit because of integer division rounding) and the full deposit_b.
    let used_a = holder_a_before - holder_a_after;
    let used_b = holder_b_before - holder_b_after;
    assert_eq!(used_b, deposit_b, "amount_b should be fully used");
    // used_a must be close to deposit_a - never the unbounded raw value
    // (deposit_a + 10). If the bug were still here we'd see something
    // wildly off (or a transaction failure on transfer_checked).
    assert!(
        used_a <= deposit_a + 1 && used_a + 1 >= deposit_a,
        "used_a {} should clamp to ~deposit_a {} (±1 for integer division)",
        used_a,
        deposit_a
    );
}

/// Test E: a deposit so small that one clamped side rounds to zero must
/// revert with `DepositAmountTooSmall` rather than mint LP tokens against a
/// zero contribution.
#[test]
fn test_deposit_too_small_for_ratio_reverts() {
    let mut ts = setup_pool(4_000_000, 1_000_000);

    // Opened at 4M:1M (A is "cheaper" - 4 A per 1 B). To force amount_b to
    // round down to zero, the depositor must offer < 4 minor units of A
    // (so amount_b_required = amount_a * 1M / 4M = 0). We offer 1 minor unit
    // of A and a large amount_b.
    assert_error_code(
        send_deposit(&mut ts, 1, 1_000_000),
        AmmError::DepositAmountTooSmall,
        "DepositAmountTooSmall",
    );
}

/// Test F: LP-mint correctness for a subsequent deposit at the current ratio.
/// With the Uniswap V2 formula `min(a*total/pool_a, b*total/pool_b)`, where
/// `total` is the LP supply plus the unminted `MINIMUM_LIQUIDITY` floor, an
/// equal-ratio deposit must mint LP tokens exactly proportional to its share
/// of the pool. Previously the program used `sqrt(a*b)` for *all* deposits,
/// which over- or under-minted depending on pool size and broke
/// proportionality.
#[test]
fn test_lp_mint_proportional_to_share_of_pool() {
    let mut ts = setup_pool(4_000_000, 1_000_000);

    // The pool opened with 4M : 1M. sqrt(4M * 1M) = 2_000_000. Minus
    // MINIMUM_LIQUIDITY (100) → creator LP balance = 1_999_900, which is
    // also the total LP supply (we don't mint the locked floor anywhere).
    let lp_supply_initial = get_token_account_balance(&ts.svm, &ts.liquidity_account).unwrap();
    let expected_initial: u64 = 2_000_000 - 100;
    assert_eq!(
        lp_supply_initial, expected_initial,
        "the creator's LP balance should equal sqrt(a*b) - MINIMUM_LIQUIDITY"
    );

    // Second deposit at the same 4:1 ratio doubles the pool. The proportional
    // formula must mint exactly `lp_supply_initial + MINIMUM_LIQUIDITY` more
    // LP: the first deposit's whole `sqrt(a*b)`, floor included, because the
    // second depositor owns exactly as much of the pool as it does.
    let lp_before_second = get_token_account_balance(&ts.svm, &ts.liquidity_account).unwrap();
    send_deposit(&mut ts, 4_000_000, 1_000_000).expect("second deposit");
    let lp_after_second = get_token_account_balance(&ts.svm, &ts.liquidity_account).unwrap();

    let minted_on_second = lp_after_second - lp_before_second;
    // min(4M * 2_000_000 / 4M, 1M * 2_000_000 / 1M) = 2_000_000.
    let expected_second: u64 = 2_000_000;
    assert_eq!(
        minted_on_second, expected_second,
        "second deposit (same ratio, same size) should mint the initial \
         deposit's LP amount plus the locked floor"
    );

    // Minted and burned LP tokens are the same fraction of the pool, so
    // burning what the second deposit minted returns that deposit exactly.
    // Dividing the deposit by the bare supply would have minted 1_999_900
    // here, redeemable for only 3_999_900 of the 4_000_000 A deposited.
    let pool_a_before = get_token_account_balance(&ts.svm, &ts.pool_a).unwrap();
    let withdraw = withdraw_ix_with_min(&ts, minted_on_second, 0, 0);
    send_transaction_from_instructions(
        &mut ts.svm,
        vec![withdraw],
        &[&ts.payer, &ts.admin],
        &ts.payer.pubkey(),
        None,
    )
    .expect("withdraw the second deposit's LP");
    let pool_a_after = get_token_account_balance(&ts.svm, &ts.pool_a).unwrap();
    assert_eq!(
        pool_a_before - pool_a_after,
        4_000_000,
        "burning the second deposit's LP returns the A it deposited"
    );
}

/// Test G: LP-mint correctness after a swap has shifted the pool ratio. The
/// effective reserves differ from the seeded ratio; LP minting must use
/// the post-swap effective reserves (vault balance minus admin fees) to
/// keep shares honest.
#[test]
fn test_lp_mint_after_swap_uses_effective_reserves() {
    let mut ts = setup_pool(10_000_000, 10_000_000);

    // Seed 10M : 10M, then swap A→B so the pool shifts off 1:1.
    let lp_after_initial = get_token_account_balance(&ts.svm, &ts.liquidity_account).unwrap();
    // The divisor counts the unminted MINIMUM_LIQUIDITY floor as supply.
    let total_supply_before_second = lp_after_initial + MINIMUM_LIQUIDITY;

    let swap_in = 1_000_000u64;
    swap_a_to_b(&mut ts, swap_in);

    // Read post-swap effective reserves directly from onchain state.
    let pool_a_after_swap = get_token_account_balance(&ts.svm, &ts.pool_a).unwrap();
    let pool_b_after_swap = get_token_account_balance(&ts.svm, &ts.pool_b).unwrap();
    let admin_owed_a: u64 = {
        let account = ts.svm.get_account(&ts.pool_config_key).unwrap();
        let start = 8 + 32 * 3;
        u64::from_le_bytes(account.data[start..start + 8].try_into().unwrap())
    };
    let effective_pool_a = pool_a_after_swap - admin_owed_a;
    let effective_pool_b = pool_b_after_swap;

    // Deposit at exactly the effective ratio. Pick deposit_b, derive deposit_a.
    let deposit_b: u64 = 1_000_000;
    let deposit_a =
        ((deposit_b as u128) * (effective_pool_a as u128) / (effective_pool_b as u128)) as u64;

    // Expected LP minted = min(a*total/pool_a, b*total/pool_b) using the
    // *clamped* (a, b) the program actually transfers. After clamp at the
    // exact ratio, the binding side is whichever clamp picks: in
    // deposit_liquidity, `amount_b_required = amount_a * pool_b / pool_a`.
    // We pass `deposit_a` exactly, so amount_b_required = deposit_a * pool_b
    // / pool_a, which rounds down to ≤ deposit_b. The program then uses
    // (deposit_a, amount_b_required). Compute the expected LP from that.
    let amount_b_used =
        ((deposit_a as u128) * (effective_pool_b as u128) / (effective_pool_a as u128)) as u64;
    let expected_liquidity_from_a =
        (deposit_a as u128) * (total_supply_before_second as u128) / (effective_pool_a as u128);
    let expected_liquidity_from_b =
        (amount_b_used as u128) * (total_supply_before_second as u128) / (effective_pool_b as u128);
    let expected_liquidity = expected_liquidity_from_a.min(expected_liquidity_from_b) as u64;

    let lp_before = get_token_account_balance(&ts.svm, &ts.liquidity_account).unwrap();
    send_deposit(&mut ts, deposit_a, deposit_b).expect("post-swap deposit");
    let lp_after = get_token_account_balance(&ts.svm, &ts.liquidity_account).unwrap();

    let minted = lp_after - lp_before;
    assert_eq!(
        minted, expected_liquidity,
        "LP minted on post-swap deposit must match share-of-effective-pool math"
    );
}

/// Test H: the donation (inflation) attack. An attacker opens the pool with
/// the smallest deposit that clears the floor, so they hold 1 LP token and 101
/// units of supply share the reserves (their 1 plus the unminted 100). They
/// then donate straight to the vaults to make each unit of supply expensive,
/// hoping a later deposit rounds down to zero LP tokens. Because deposits
/// divide by the same `supply + MINIMUM_LIQUIDITY` as withdrawals, a donation
/// as large as the victim's deposit is nowhere near enough: the victim is
/// minted their share, and the attacker cannot get the donation back, because
/// 100 of the 101 units it was spread over belong to no one.
#[test]
fn test_donation_cannot_round_a_later_deposit_to_zero() {
    let mut ts = setup_pool(101, 101);

    // sqrt(101 * 101) = 101, minus the 100 floor: the attacker holds 1 LP.
    assert_eq!(
        get_token_account_balance(&ts.svm, &ts.liquidity_account).unwrap(),
        1
    );

    // The donation: tokens sent straight to the vaults, no LP minted.
    let donation: u64 = 1_000_000;
    mint_tokens_to_token_account(
        &mut ts.svm,
        &ts.mint_a,
        &ts.pool_a,
        donation,
        &ts.admin,
        None,
    )
    .unwrap();
    mint_tokens_to_token_account(
        &mut ts.svm,
        &ts.mint_b,
        &ts.pool_b,
        donation,
        &ts.admin,
        None,
    )
    .unwrap();

    // The victim deposits exactly as much as was donated. Dividing by the
    // bare supply of 1 would mint 1_000_000 * 1 / 1_000_101 = 0 LP tokens.
    let victim = fund_depositor(&mut ts, donation, donation);
    send_deposit_from(&mut ts, &victim, donation, donation)
        .expect("victim deposit mints LP tokens");

    // 1_000_000 * 101 / 1_000_101 = 100 LP tokens.
    assert_eq!(
        get_token_account_balance(&ts.svm, &victim.lp_token).unwrap(),
        100
    );

    // The attacker exits. Their 1 LP token is 1 of 201 units of supply over a
    // 2_000_101 reserve: 9_950 of each token, back from a 1_000_101 outlay.
    let attacker_exit = withdraw_ix_with_min(&ts, 1, 0, 0);
    let attacker_a_before = get_token_account_balance(&ts.svm, &ts.holder_account_a).unwrap();
    send_transaction_from_instructions(
        &mut ts.svm,
        vec![attacker_exit],
        &[&ts.payer, &ts.admin],
        &ts.payer.pubkey(),
        None,
    )
    .expect("attacker withdraws");
    let attacker_a_back =
        get_token_account_balance(&ts.svm, &ts.holder_account_a).unwrap() - attacker_a_before;
    assert_eq!(attacker_a_back, 9_950);
    assert!(
        attacker_a_back < donation / 100,
        "the attacker recovers under 1% of the donation"
    );
}

/// Test I: once every LP token is burned, the floor's share of the reserves
/// is still in the pool, so the next deposit is clamped to the floor's ratio
/// and mints against the floor alone. Dividing by the bare supply of
/// zero would mint nothing and leave the pool unable to take deposits again.
#[test]
fn test_deposit_after_every_lp_token_is_burned() {
    let mut ts = setup_pool(4_000_000, 4_000_000);
    let lp = get_token_account_balance(&ts.svm, &ts.liquidity_account).unwrap();

    // Burn all 3_999_900 LP tokens: 3_999_900 * 4_000_000 / 4_000_000 of
    // each side leaves, and the floor's 100 of each side stays.
    let withdraw_all = withdraw_ix_with_min(&ts, lp, 0, 0);
    send_transaction_from_instructions(
        &mut ts.svm,
        vec![withdraw_all],
        &[&ts.payer, &ts.admin],
        &ts.payer.pubkey(),
        None,
    )
    .expect("withdraw everything");
    assert_eq!(get_token_account_balance(&ts.svm, &ts.pool_a).unwrap(), 100);
    assert_eq!(get_token_account_balance(&ts.svm, &ts.pool_b).unwrap(), 100);

    // 1_000_000 * (0 + 100) / 100 = 1_000_000 LP tokens.
    send_deposit(&mut ts, 1_000_000, 1_000_000).expect("deposit into the emptied pool");
    assert_eq!(
        get_token_account_balance(&ts.svm, &ts.liquidity_account).unwrap(),
        1_000_000
    );
}

// ---------------------------------------------------------------------------
// Slippage protection + invariant tests
// ---------------------------------------------------------------------------

/// Helper: build a `swap_tokens` ix with a custom `min_output_amount`.
fn swap_a_to_b_ix(ts: &TestSetup, input_amount: u64, min_output_amount: u64) -> Instruction {
    Instruction::new_with_bytes(
        ts.program_id,
        &swap_example::instruction::SwapTokens {
            input_is_token_a: true,
            input_amount,
            min_output_amount,
        }
        .data(),
        swap_example::accounts::SwapTokensAccountConstraints {
            config: ts.config_key,
            pool_config: ts.pool_config_key,
            trader: ts.admin.pubkey(),
            mint_a: ts.mint_a,
            mint_b: ts.mint_b,
            pool_a: ts.pool_a,
            pool_b: ts.pool_b,
            token_a: ts.holder_account_a,
            token_b: ts.holder_account_b,
            payer: ts.payer.pubkey(),
            token_program: token_program_id(),
            associated_token_program: ata_program_id(),
            system_program: system_program::ID,
        }
        .to_account_metas(None),
    )
}

/// Helper: build a `deposit_liquidity` ix with a custom `minimum_lp_tokens_out`.
fn deposit_ix_with_min_lp(
    ts: &TestSetup,
    amount_a: u64,
    amount_b: u64,
    minimum_lp_tokens_out: u64,
) -> Instruction {
    Instruction::new_with_bytes(
        ts.program_id,
        &swap_example::instruction::DepositLiquidity {
            amount_a,
            amount_b,
            minimum_lp_tokens_out,
        }
        .data(),
        swap_example::accounts::DepositLiquidityAccountConstraints {
            pool_config: ts.pool_config_key,
            depositor: ts.admin.pubkey(),
            liquidity_provider_mint: ts.liquidity_provider_mint,
            mint_a: ts.mint_a,
            mint_b: ts.mint_b,
            pool_a: ts.pool_a,
            pool_b: ts.pool_b,
            liquidity_provider_token: ts.liquidity_account,
            token_a: ts.holder_account_a,
            token_b: ts.holder_account_b,
            payer: ts.payer.pubkey(),
            token_program: token_program_id(),
            associated_token_program: ata_program_id(),
            system_program: system_program::ID,
        }
        .to_account_metas(None),
    )
}

/// Helper: build a `withdraw_liquidity` ix with custom slippage floors.
fn withdraw_ix_with_min(
    ts: &TestSetup,
    amount: u64,
    minimum_token_a_out: u64,
    minimum_token_b_out: u64,
) -> Instruction {
    Instruction::new_with_bytes(
        ts.program_id,
        &swap_example::instruction::WithdrawLiquidity {
            amount,
            minimum_token_a_out,
            minimum_token_b_out,
        }
        .data(),
        swap_example::accounts::WithdrawLiquidityAccountConstraints {
            config: ts.config_key,
            pool_config: ts.pool_config_key,
            withdrawer: ts.admin.pubkey(),
            liquidity_provider_mint: ts.liquidity_provider_mint,
            mint_a: ts.mint_a,
            mint_b: ts.mint_b,
            pool_a: ts.pool_a,
            pool_b: ts.pool_b,
            liquidity_provider_token: ts.liquidity_account,
            token_a: ts.holder_account_a,
            token_b: ts.holder_account_b,
            payer: ts.payer.pubkey(),
            token_program: token_program_id(),
            associated_token_program: ata_program_id(),
            system_program: system_program::ID,
        }
        .to_account_metas(None),
    )
}

/// Slippage test: a swap with `min_output_amount` strictly higher than the
/// achievable output must revert with `SlippageExceeded` rather than fill
/// at a worse rate.
#[test]
fn test_swap_reverts_when_output_below_min() {
    let mut ts = setup_pool(4_000_000, 1_000_000);
    // A 4:1 pool, so 1M of A in gives ~237k of B after a 5% fee.

    // First: prove the swap *would* succeed with a permissive floor.
    let baseline_ix = swap_a_to_b_ix(&ts, 1_000_000, 1);
    let before_b = get_token_account_balance(&ts.svm, &ts.holder_account_b).unwrap();
    send_transaction_from_instructions(
        &mut ts.svm,
        vec![baseline_ix],
        &[&ts.payer, &ts.admin],
        &ts.payer.pubkey(),
        None,
    )
    .expect("baseline swap should succeed");
    let after_b = get_token_account_balance(&ts.svm, &ts.holder_account_b).unwrap();
    let actual_output = after_b - before_b;
    assert!(actual_output > 0, "baseline swap should produce some B");

    // Reset and try the same swap with `min_output_amount = actual + 1`. It
    // must revert because the pool can't beat the previous output (in fact
    // it can't even match it - the first swap shifted the ratio).
    let mut ts = setup_pool(4_000_000, 1_000_000);
    let too_high = actual_output + 1;
    let strict_ix = swap_a_to_b_ix(&ts, 1_000_000, too_high);
    let result = send_transaction_from_instructions(
        &mut ts.svm,
        vec![strict_ix],
        &[&ts.payer, &ts.admin],
        &ts.payer.pubkey(),
        None,
    );
    assert_error_code(result, AmmError::SlippageExceeded, "SlippageExceeded");
}

/// Slippage test: a deposit with `minimum_lp_tokens_out` strictly higher
/// than the achievable LP mint amount must revert with
/// `DepositBelowMinimum`.
#[test]
fn test_deposit_reverts_when_lp_below_min() {
    let mut ts = setup_pool(4_000_000, 1_000_000);

    // Compute the LP that a `(4M, 1M)` deposit at the current ratio would
    // mint, using the same formula as the program (no probe tx needed):
    //   liquidity = min(a*total/pool_a, b*total/pool_b)
    // where total = LP supply + MINIMUM_LIQUIDITY. Effective reserves == raw
    // reserves here because no swaps have happened.
    let total_supply =
        get_token_account_balance(&ts.svm, &ts.liquidity_account).unwrap() + MINIMUM_LIQUIDITY;
    let pool_a_amount = get_token_account_balance(&ts.svm, &ts.pool_a).unwrap();
    let pool_b_amount = get_token_account_balance(&ts.svm, &ts.pool_b).unwrap();
    let lp_from_a = (4_000_000u128 * total_supply as u128) / pool_a_amount as u128;
    let lp_from_b = (1_000_000u128 * total_supply as u128) / pool_b_amount as u128;
    let achievable_lp = lp_from_a.min(lp_from_b) as u64;

    // Require *strictly more* than that - the deposit must revert.
    let strict_ix = deposit_ix_with_min_lp(&ts, 4_000_000, 1_000_000, achievable_lp + 1);
    let result = send_transaction_from_instructions(
        &mut ts.svm,
        vec![strict_ix],
        &[&ts.payer, &ts.admin],
        &ts.payer.pubkey(),
        None,
    );
    assert_error_code(result, AmmError::DepositBelowMinimum, "DepositBelowMinimum");

    // Sanity: the same deposit with `achievable_lp` as the floor succeeds.
    let ok_ix = deposit_ix_with_min_lp(&ts, 4_000_000, 1_000_000, achievable_lp);
    send_transaction_from_instructions(
        &mut ts.svm,
        vec![ok_ix],
        &[&ts.payer, &ts.admin],
        &ts.payer.pubkey(),
        None,
    )
    .expect("deposit at exact LP floor should succeed");
}

/// Slippage test: a withdrawal with `minimum_token_a_out` or
/// `minimum_token_b_out` strictly higher than the achievable output must
/// revert with `WithdrawalBelowMinimum`.
#[test]
fn test_withdraw_reverts_when_below_min() {
    let mut ts = setup_pool(4_000_000, 4_000_000);
    let lp = get_token_account_balance(&ts.svm, &ts.liquidity_account).unwrap();

    // Burning half the LP at a 4M:4M pool returns ~2M of each side, but the
    // exact amount is `lp/2 * 4_000_000 / (lp_supply + MINIMUM_LIQUIDITY)`.
    // Demand 4M of A out of a half-burn - clearly impossible, must revert.
    let strict_ix = withdraw_ix_with_min(&ts, lp / 2, 4_000_000, 0);
    let result = send_transaction_from_instructions(
        &mut ts.svm,
        vec![strict_ix],
        &[&ts.payer, &ts.admin],
        &ts.payer.pubkey(),
        None,
    );
    assert_error_code(
        result,
        AmmError::WithdrawalBelowMinimum,
        "WithdrawalBelowMinimum",
    );

    // Same on the B side.
    let strict_ix_b = withdraw_ix_with_min(&ts, lp / 2, 0, 4_000_000);
    let result_b = send_transaction_from_instructions(
        &mut ts.svm,
        vec![strict_ix_b],
        &[&ts.payer, &ts.admin],
        &ts.payer.pubkey(),
        None,
    );
    assert_error_code(
        result_b,
        AmmError::WithdrawalBelowMinimum,
        "WithdrawalBelowMinimum",
    );
}

/// Slippage test: passing `min_output_amount = 0` is the explicit
/// "I accept any non-zero output" signal - this is the documented escape
/// hatch and must still succeed.
#[test]
fn test_swap_with_zero_min_output_still_succeeds() {
    let mut ts = setup_pool(4_000_000, 1_000_000);

    let before_b = get_token_account_balance(&ts.svm, &ts.holder_account_b).unwrap();
    let ix = swap_a_to_b_ix(&ts, 1_000_000, 0);
    send_transaction_from_instructions(
        &mut ts.svm,
        vec![ix],
        &[&ts.payer, &ts.admin],
        &ts.payer.pubkey(),
        None,
    )
    .expect("swap with min_output_amount=0 must succeed");
    let after_b = get_token_account_balance(&ts.svm, &ts.holder_account_b).unwrap();
    assert!(after_b > before_b, "B balance should increase");
}

/// Helper: build a `swap_tokens` ix that trades token B in for token A.
fn swap_b_to_a_ix(ts: &TestSetup, input_amount: u64, min_output_amount: u64) -> Instruction {
    Instruction::new_with_bytes(
        ts.program_id,
        &swap_example::instruction::SwapTokens {
            input_is_token_a: false,
            input_amount,
            min_output_amount,
        }
        .data(),
        swap_example::accounts::SwapTokensAccountConstraints {
            config: ts.config_key,
            pool_config: ts.pool_config_key,
            trader: ts.admin.pubkey(),
            mint_a: ts.mint_a,
            mint_b: ts.mint_b,
            pool_a: ts.pool_a,
            pool_b: ts.pool_b,
            token_a: ts.holder_account_a,
            token_b: ts.holder_account_b,
            payer: ts.payer.pubkey(),
            token_program: token_program_id(),
            associated_token_program: ata_program_id(),
            system_program: system_program::ID,
        }
        .to_account_metas(None),
    )
}

/// B→A regression test: the trader must pay the pool exactly `input_amount`
/// of token B, not some other quantity. This pins the trader-to-pool transfer
/// amount in the `input_is_token_a = false` branch, which once shipped a
/// wrong-variable bug (it transferred `output` of token B instead of
/// `input_amount`, so the trader underpaid for every B→A swap).
#[test]
fn test_swap_b_to_a_trader_pays_full_input() {
    let mut ts = setup_pool(4_000_000, 1_000_000);
    // Opened at 4:1 so the B side is the scarce asset and a B→A swap returns
    // a multiple of its input in A.

    let holder_a_before = get_token_account_balance(&ts.svm, &ts.holder_account_a).unwrap();
    let holder_b_before = get_token_account_balance(&ts.svm, &ts.holder_account_b).unwrap();
    let pool_a_before = get_token_account_balance(&ts.svm, &ts.pool_a).unwrap();
    let pool_b_before = get_token_account_balance(&ts.svm, &ts.pool_b).unwrap();

    let input_amount = 100_000u64;
    let swap_ix = swap_b_to_a_ix(&ts, input_amount, 1);
    send_transaction_from_instructions(
        &mut ts.svm,
        vec![swap_ix],
        &[&ts.payer, &ts.admin],
        &ts.payer.pubkey(),
        None,
    )
    .expect("B→A swap should succeed");

    let holder_a_after = get_token_account_balance(&ts.svm, &ts.holder_account_a).unwrap();
    let holder_b_after = get_token_account_balance(&ts.svm, &ts.holder_account_b).unwrap();
    let pool_a_after = get_token_account_balance(&ts.svm, &ts.pool_a).unwrap();
    let pool_b_after = get_token_account_balance(&ts.svm, &ts.pool_b).unwrap();

    // The trader pays exactly input_amount of B...
    assert_eq!(
        holder_b_before - holder_b_after,
        input_amount,
        "trader must pay the pool the full input_amount of token B"
    );
    assert_eq!(
        pool_b_after - pool_b_before,
        input_amount,
        "pool must receive the full input_amount of token B"
    );

    // ...and receives a positive amount of A, conserved against the pool.
    let output = holder_a_after - holder_a_before;
    assert!(output > 0, "trader should receive token A");
    assert_eq!(
        pool_a_before - pool_a_after,
        output,
        "token A out of the pool must equal token A received by the trader"
    );
}

/// B→A invariant test: after a fee-paying B→A swap, the effective
/// (LP-claimable) `k = x * y` must not decrease. Run alongside the A→B
/// variant so both directions of the symmetric flow are exercised.
#[test]
fn test_invariant_holds_after_b_to_a_swap() {
    let mut ts = setup_pool(4_000_000, 1_000_000);

    let pool_a_before = get_token_account_balance(&ts.svm, &ts.pool_a).unwrap();
    let pool_b_before = get_token_account_balance(&ts.svm, &ts.pool_b).unwrap();
    let k_before = (pool_a_before as u128) * (pool_b_before as u128);

    let swap_ix = swap_b_to_a_ix(&ts, 100_000, 1);
    send_transaction_from_instructions(
        &mut ts.svm,
        vec![swap_ix],
        &[&ts.payer, &ts.admin],
        &ts.payer.pubkey(),
        None,
    )
    .expect("B→A swap should succeed");

    let pool_a_after = get_token_account_balance(&ts.svm, &ts.pool_a).unwrap();
    let pool_b_after = get_token_account_balance(&ts.svm, &ts.pool_b).unwrap();
    // The swap input was on the B side, so the admin fee accrued on B.
    // PoolConfig layout: 8 (discriminator) + 32*3 (config, mint_a, mint_b)
    // + 8 (admin_fees_owed_a) → admin_fees_owed_b starts at byte 112.
    let admin_owed_b: u64 = {
        let account = ts.svm.get_account(&ts.pool_config_key).unwrap();
        let start = 8 + 32 * 3 + 8;
        u64::from_le_bytes(account.data[start..start + 8].try_into().unwrap())
    };
    let effective_a_after = pool_a_after;
    let effective_b_after = pool_b_after - admin_owed_b;
    let k_after = (effective_a_after as u128) * (effective_b_after as u128);

    assert!(
        k_after >= k_before,
        "effective invariant must not decrease across a B→A swap: \
         before={k_before}, after={k_after}"
    );
}

/// Invariant-check test: a normal swap leaves the effective `k = x * y`
/// at least as high as before (LP fee adds to LP-claimable reserves; admin
/// slice is excluded). This is the runtime guard that catches "the math
/// gave away too much" bugs - verify the happy path doesn't trip it.
#[test]
fn test_invariant_holds_after_normal_swap() {
    let mut ts = setup_pool(4_000_000, 1_000_000);

    // Read effective reserves before.
    let pool_a_before = get_token_account_balance(&ts.svm, &ts.pool_a).unwrap();
    let pool_b_before = get_token_account_balance(&ts.svm, &ts.pool_b).unwrap();
    // No swaps yet → admin_fees_owed_* = 0, so effective == raw.
    let k_before = (pool_a_before as u128) * (pool_b_before as u128);

    // Do an A→B swap and verify it succeeds.
    swap_a_to_b(&mut ts, 1_000_000);

    // Compute effective reserves after. We need to subtract admin_fees_owed_a
    // (the swap was input_is_token_a = true, so the admin fee accrued on A).
    let pool_a_after = get_token_account_balance(&ts.svm, &ts.pool_a).unwrap();
    let pool_b_after = get_token_account_balance(&ts.svm, &ts.pool_b).unwrap();
    // PoolConfig layout: 8 (discriminator) + 32*3 (config, mint_a, mint_b) →
    // admin_fees_owed_a starts at byte 104.
    let admin_owed_a: u64 = {
        let account = ts.svm.get_account(&ts.pool_config_key).unwrap();
        let start = 8 + 32 * 3;
        u64::from_le_bytes(account.data[start..start + 8].try_into().unwrap())
    };
    let effective_a_after = pool_a_after - admin_owed_a;
    let effective_b_after = pool_b_after;
    let k_after = (effective_a_after as u128) * (effective_b_after as u128);

    assert!(
        k_after >= k_before,
        "effective invariant must not decrease across a fee-paying swap: \
         before={k_before}, after={k_after}"
    );
}

/// The floor boundary. A deposit whose square root is exactly
/// `MINIMUM_LIQUIDITY` would open a pool and mint its creator nothing, so it
/// is refused with `DepositTooSmall` and nothing is created; one unit above
/// it opens the pool and leaves the creator 1 LP token.
#[test]
fn test_initialize_pool_rejects_sqrt_equal_to_floor() {
    let mut ts = setup_config_and_mints();
    // sqrt(100 * 100) = 100 = MINIMUM_LIQUIDITY.
    assert_error_code(
        send_initialize_pool(&mut ts, MINIMUM_LIQUIDITY, MINIMUM_LIQUIDITY),
        AmmError::DepositTooSmall,
        "DepositTooSmall",
    );
    assert!(ts.svm.get_account(&ts.pool_config_key).is_none());

    // sqrt(101 * 101) = 101: the smallest pool that opens.
    send_initialize_pool(&mut ts, MINIMUM_LIQUIDITY + 1, MINIMUM_LIQUIDITY + 1)
        .expect("a square root one above the floor opens the pool");
    assert_eq!(
        get_token_account_balance(&ts.svm, &ts.liquidity_account).unwrap(),
        1
    );
}

/// The fee rounds against the trader. 1_000_001 of A at 500 bps is a fee of
/// 50_000.05, charged as 50_001; the admin's 1667 bps of that is 8_335.17,
/// owed as 8_336. The curve prices the 950_000 that remain:
/// `950_000 * 1_000_000 / (4_000_000 + 950_000) = 191_919`.
#[test]
fn test_swap_fee_rounds_up() {
    let mut ts = setup_pool(4_000_000, 1_000_000);
    let holder_b_before = get_token_account_balance(&ts.svm, &ts.holder_account_b).unwrap();

    let input = 1_000_001u64;
    assert_eq!(ceiled_fee(input, 500), 50_001);
    assert_eq!(ceiled_admin_portion(50_001, 1667), 8_336);
    swap_a_to_b(&mut ts, input);

    let admin_owed_a: u64 = {
        let account = ts.svm.get_account(&ts.pool_config_key).unwrap();
        let start = 8 + 32 * 3;
        u64::from_le_bytes(account.data[start..start + 8].try_into().unwrap())
    };
    assert_eq!(admin_owed_a, 8_336, "the admin's slice rounds up");
    assert_eq!(
        get_token_account_balance(&ts.svm, &ts.holder_account_b).unwrap() - holder_b_before,
        191_919,
        "the output is priced from the input minus the rounded-up fee"
    );
    assert_eq!(
        get_token_account_balance(&ts.svm, &ts.pool_a).unwrap(),
        4_000_000 + input,
        "the trader pays the whole input; the fee is taken from it"
    );
}

/// The reserves are the associated token accounts of `pool_config`, whose
/// address comes only from the config and the two mints, so anyone can work
/// it out for any pair before a pool exists. Mallory creates both reserve
/// accounts first, paying their rent, and even sends 1 token A into the
/// token-A reserve. The pool still opens: the first deposit lands on top of
/// her token, and the creator's LP tokens claim all of it.
#[test]
fn test_initialize_pool_when_reserves_already_exist() {
    let mut ts = setup_config_and_mints();
    let mallory = create_wallet(&mut ts.svm, 1_000_000_000).unwrap();
    let (pool_config_key, mint_a, mint_b) = (ts.pool_config_key, ts.mint_a, ts.mint_b);
    create_associated_token_account(&mut ts.svm, &pool_config_key, &mint_a, &mallory, None)
        .unwrap();
    create_associated_token_account(&mut ts.svm, &pool_config_key, &mint_b, &mallory, None)
        .unwrap();
    let pool_a = ts.pool_a;
    let admin = ts.admin.insecure_clone();
    mint_tokens_to_token_account(&mut ts.svm, &mint_a, &pool_a, 1_000_000, &admin, None).unwrap();

    send_initialize_pool(&mut ts, 4_000_000, 1_000_000).expect("open the pool");

    assert_eq!(
        get_token_account_balance(&ts.svm, &ts.pool_a).unwrap(),
        5_000_000
    );
    assert_eq!(
        get_token_account_balance(&ts.svm, &ts.pool_b).unwrap(),
        1_000_000
    );
    // The LP tokens are priced from the deposit alone:
    // sqrt(4_000_000 * 1_000_000) = 2_000_000, minus the 100 floor.
    assert_eq!(
        get_token_account_balance(&ts.svm, &ts.liquidity_account).unwrap(),
        2_000_000 - MINIMUM_LIQUIDITY
    );
}
