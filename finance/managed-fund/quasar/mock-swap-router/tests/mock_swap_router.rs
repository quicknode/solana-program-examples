//! quasar-test integration tests for the mock swap router: initialize it, set
//! a rate (which also creates the USDC treasury), then swap USDC for an asset,
//! asserting the minted amounts and treasury flows.

use {
    quasar_lang::{
        Address,
        sysvar::{Rent, SysvarData},
        wrapper::ProgramId,
    },
    quasar_mock_swap_router::{
        ID, SetRateArgs, SwapUsdcForAssetArgs, errors::RouterError, state::RouterConfig,
    },
    quasar_spl::token::Token,
    quasar_test::{Outcome, Test},
    solana_program_option::COption,
    solana_program_pack::Pack,
    spl_token_interface::state::{Account as TokenAccount, AccountState, Mint},
};

const SYSTEM: Address = Address::new_from_array([0; 32]);
const DECIMALS: u8 = 6;
const RATE: u64 = 250_000_000; // USDC minor units per whole asset token ($250)

// Deterministic addresses.
const AUTHORITY: Address = Address::new_from_array([1; 32]);
const USDC_MINT: Address = Address::new_from_array([2; 32]);
const ASSET_MINT: Address = Address::new_from_array([3; 32]);
const CALLER_USDC: Address = Address::new_from_array([4; 32]);
const CALLER_ASSET: Address = Address::new_from_array([5; 32]);

fn pda(seeds: &[&[u8]]) -> Address {
    Address::find_program_address(seeds, &ID).0
}

fn add_mint(test: &mut Test, key: Address, authority: Address, decimals: u8) {
    let mut data = vec![0; Mint::LEN];
    Mint {
        mint_authority: COption::Some(authority),
        supply: 0,
        decimals,
        is_initialized: true,
        freeze_authority: COption::None,
    }
    .pack_into_slice(&mut data);
    let lamports = test.rent(Mint::LEN);
    test.set(key, Token::ID, lamports, data);
}

fn add_token_account(test: &mut Test, key: Address, mint: Address, owner: Address, amount: u64) {
    let mut data = vec![0; TokenAccount::LEN];
    TokenAccount {
        mint,
        owner,
        amount,
        state: AccountState::Initialized,
        ..TokenAccount::default()
    }
    .pack_into_slice(&mut data);
    let lamports = test.rent(TokenAccount::LEN);
    test.set(key, Token::ID, lamports, data);
}

fn tokens(test: &Test, key: Address) -> u64 {
    TokenAccount::unpack(test.data(&key))
        .unwrap_or_else(|error| panic!("{key} is not a token account: {error}"))
        .amount
}

/// The loader that owns every upgradeable program and its `ProgramData`
/// account.
const UPGRADEABLE_LOADER_ID: Address =
    Address::from_str_const("BPFLoaderUpgradeab1e11111111111111111111111");

/// The `ProgramData` account the loader keeps for this program.
fn program_data_address() -> Address {
    Address::find_program_address(&[ID.as_ref()], &UPGRADEABLE_LOADER_ID).0
}

/// Install this program's `ProgramData` account naming `upgrade_authority`,
/// as a real deploy by that wallet would. The layout is a 4-byte tag, an
/// 8-byte slot, a 1-byte "has authority" flag, then the authority's address.
fn add_program_data(test: &mut Test, upgrade_authority: Address) {
    let mut data = vec![3, 0, 0, 0];
    data.extend_from_slice(&0u64.to_le_bytes());
    data.push(1);
    data.extend_from_slice(upgrade_authority.as_ref());
    test.set(
        program_data_address(),
        UPGRADEABLE_LOADER_ID,
        1_000_000_000,
        data,
    );
}

/// `initialize_router` with every account in field order.
fn initialize_router(test: &mut Test, authority: Address, router_config: Address) -> Outcome {
    test.run(quasar_mock_swap_router::initialize_router::instruction(
        (
            authority,
            USDC_MINT,
            router_config,
            program_data_address(),
            Rent::ID,
            Token::ID,
            SYSTEM,
        ),
        (),
    ))
}

/// Maria (`AUTHORITY`) deployed the router, so she is its upgrade authority.
/// Before she has created the router config, Mallory calls
/// `initialize_router`. The config can only be created once and its authority
/// sets the rate every swap trades at, so if the first caller could create it
/// Mallory would set the rates for good. Only the upgrade authority may
/// create it.
#[test]
fn only_the_upgrade_authority_can_create_the_router() {
    const MALLORY: Address = Address::new_from_array([99; 32]);
    let mut test = Test::new(ID, "quasar_mock_swap_router");
    test.add_elf(Token::ID, Test::spl_token_elf());
    let router_config = pda(&[b"router_config"]);

    test.set(AUTHORITY, SYSTEM, 10_000_000_000, vec![]);
    test.set(MALLORY, SYSTEM, 10_000_000_000, vec![]);
    add_mint(&mut test, USDC_MINT, AUTHORITY, DECIMALS);
    add_program_data(&mut test, AUTHORITY);
    // Every account an instruction names must exist, so the router config
    // starts as an empty system account.
    test.set(router_config, SYSTEM, 0, vec![]);

    initialize_router(&mut test, MALLORY, router_config).fails(RouterError::NotUpgradeAuthority);
    assert!(
        test.data(&router_config).is_empty() && test.lamports(&router_config) == 0,
        "Mallory created the router config"
    );

    // Maria creates the router config and is recorded as its authority.
    initialize_router(&mut test, AUTHORITY, router_config).succeeds();
    assert_eq!(
        test.read::<RouterConfig>(&router_config).authority,
        AUTHORITY
    );
}

#[test]
fn initialize_and_swap_usdc_for_asset() {
    let mut test = Test::new(ID, "quasar_mock_swap_router");
    test.add_elf(Token::ID, Test::spl_token_elf());

    let router_config = pda(&[b"router_config"]);
    let treasury = pda(&[b"treasury"]);
    let rate = pda(&[b"rate", ASSET_MINT.as_ref()]);

    const USDC_IN: u64 = 1_000;
    // 1,000 USDC minor units buy 1,000 * 10^6 / 250,000,000 = 4 asset minor units.
    const ASSET_OUT: u64 = USDC_IN * 10u64.pow(DECIMALS as u32) / RATE; // 4

    test.set(AUTHORITY, SYSTEM, 10_000_000_000, vec![]);
    add_mint(&mut test, USDC_MINT, AUTHORITY, DECIMALS);
    // The asset mint's authority is the router config account, so the router
    // can mint it.
    add_mint(&mut test, ASSET_MINT, router_config, DECIMALS);
    add_token_account(&mut test, CALLER_USDC, USDC_MINT, AUTHORITY, USDC_IN);
    add_token_account(&mut test, CALLER_ASSET, ASSET_MINT, AUTHORITY, 0);
    // Every account an instruction names must exist, so the accounts the
    // router creates start as empty system accounts.
    for key in [router_config, treasury, rate] {
        test.set(key, SYSTEM, 0, vec![]);
    }

    // `AUTHORITY` deployed the router, so it is the upgrade authority and the
    // only wallet that can create the router config.
    add_program_data(&mut test, AUTHORITY);

    initialize_router(&mut test, AUTHORITY, router_config).succeeds();
    test.run(quasar_mock_swap_router::set_rate::instruction(
        (
            AUTHORITY,
            router_config,
            ASSET_MINT,
            USDC_MINT,
            rate,
            treasury,
            Rent::ID,
            Token::ID,
            SYSTEM,
        ),
        SetRateArgs {
            usdc_per_token: RATE,
        },
    ))
    .succeeds();
    test.run(quasar_mock_swap_router::swap_usdc_for_asset::instruction(
        (
            AUTHORITY,
            router_config,
            rate,
            USDC_MINT,
            ASSET_MINT,
            CALLER_USDC,
            CALLER_ASSET,
            treasury,
            Token::ID,
        ),
        SwapUsdcForAssetArgs {
            usdc_amount_in: USDC_IN,
            minimum_asset_out: ASSET_OUT,
        },
    ))
    .succeeds();

    // Caller paid all USDC and received the minted asset; the treasury holds
    // the USDC.
    assert_eq!(tokens(&test, CALLER_USDC), 0);
    assert_eq!(tokens(&test, CALLER_ASSET), ASSET_OUT);
    assert_eq!(tokens(&test, treasury), USDC_IN);
}
