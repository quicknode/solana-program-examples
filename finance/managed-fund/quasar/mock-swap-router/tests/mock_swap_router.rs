//! quasar-test integration tests for the mock swap router: initialize it, set
//! a rate (which also creates the USDC treasury), then swap USDC for an asset,
//! asserting the minted amounts and treasury flows.

use {
    quasar_lang::{
        Address,
        sysvar::{Rent, SysvarData},
        wrapper::ProgramId,
    },
    quasar_mock_swap_router::{ID, SetRateArgs, SwapUsdcForAssetArgs},
    quasar_spl::token::Token,
    quasar_test::Test,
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

    test.run(quasar_mock_swap_router::initialize_router::instruction(
        (
            AUTHORITY,
            USDC_MINT,
            router_config,
            Rent::ID,
            Token::ID,
            SYSTEM,
        ),
        (),
    ))
    .succeeds();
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
