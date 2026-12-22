//! quasar-test integration tests for the mock swap router: initialize it, set
//! a rate (which also creates the USDC treasury), then swap USDC for an asset,
//! asserting the minted amounts and treasury flows.

use {
    crate::{
        cpi::{InitializeRouterInstruction, SetRateInstruction, SwapUsdcForAssetInstruction},
        errors::RouterError,
        state::{AssetRate, RouterConfig, TreasuryPda},
    },
    quasar_test::prelude::*,
};

const DECIMALS: u8 = 6;
const RATE: u64 = 250_000_000; // USDC minor units per whole asset token ($250)

// Deterministic addresses.
const AUTHORITY: Pubkey = Pubkey::new_from_array([1; 32]);
const USDC_MINT: Pubkey = Pubkey::new_from_array([2; 32]);
const ASSET_MINT: Pubkey = Pubkey::new_from_array([3; 32]);
const CALLER_USDC: Pubkey = Pubkey::new_from_array([4; 32]);
const CALLER_ASSET: Pubkey = Pubkey::new_from_array([5; 32]);

/// The loader that owns every upgradeable program and its `ProgramData`
/// account.
const UPGRADEABLE_LOADER_ID: Pubkey =
    Pubkey::from_str_const("BPFLoaderUpgradeab1e11111111111111111111111");

/// The `ProgramData` account the loader keeps for this program.
fn program_data_address() -> Pubkey {
    Pubkey::find_program_address(&[crate::ID.as_ref()], &UPGRADEABLE_LOADER_ID).0
}

/// Install this program's `ProgramData` account naming `upgrade_authority`,
/// as a real deploy by that wallet would. The layout is a 4-byte tag, an
/// 8-byte slot, a 1-byte "has authority" flag, then the authority's address.
fn add_program_data(test: &mut Test, upgrade_authority: Pubkey) {
    let mut data = vec![3, 0, 0, 0];
    data.extend_from_slice(&0u64.to_le_bytes());
    data.push(1);
    data.extend_from_slice(upgrade_authority.as_ref());
    test.set_account(Account::new(
        program_data_address(),
        UPGRADEABLE_LOADER_ID,
        1_000_000_000,
        data,
    ));
}

/// Maria (`AUTHORITY`) deployed the router, so she is its upgrade authority.
/// Before she has created the router config, Mallory calls
/// `initialize_router`. The config can only be created once and its authority
/// sets the rate every swap trades at, so if the first caller could create it
/// Mallory would set the rates for good. Only the upgrade authority may
/// create it.
#[quasar_test]
fn only_the_upgrade_authority_can_create_the_router(test: &mut Test) {
    const MALLORY: Pubkey = Pubkey::new_from_array([99; 32]);
    let router_config = test.derive_pda(RouterConfig::seeds());

    test.add(Wallet::new().at(AUTHORITY));
    test.add(Wallet::new().at(MALLORY));
    test.add(Mint::new(AUTHORITY).at(USDC_MINT).decimals(DECIMALS));
    add_program_data(test, AUTHORITY);

    test.send(InitializeRouterInstruction {
        authority: MALLORY,
        usdc_mint: USDC_MINT,
        program_data: program_data_address(),
    })
    .fails_with(RouterError::NotUpgradeAuthority);
    assert!(
        test.account(router_config).is_none(),
        "Mallory created the router config"
    );

    // Maria creates the router config and is recorded as its authority.
    test.send(InitializeRouterInstruction {
        authority: AUTHORITY,
        usdc_mint: USDC_MINT,
        program_data: program_data_address(),
    })
    .succeeds();
    assert_eq!(
        test.read::<RouterConfig>(router_config).authority,
        AUTHORITY
    );
}

#[quasar_test]
fn initialize_and_swap_usdc_for_asset(test: &mut Test) {
    let router_config = test.derive_pda(RouterConfig::seeds());
    let treasury = test.derive_pda(TreasuryPda::seeds());
    let rate = test.derive_pda(AssetRate::seeds(&ASSET_MINT));

    const USDC_IN: u64 = 1_000;
    // 1,000 USDC minor units buy 1,000 * 10^6 / 250,000,000 = 4 asset minor units.
    const ASSET_OUT: u64 = USDC_IN * 10u64.pow(DECIMALS as u32) / RATE; // 4

    test.add(Wallet::new().at(AUTHORITY));
    test.add(Mint::new(AUTHORITY).at(USDC_MINT).decimals(DECIMALS));
    // The asset mint's authority is the router config account, so the router
    // can mint it.
    test.add(Mint::new(router_config).at(ASSET_MINT).decimals(DECIMALS));
    test.add(
        TokenAccount::new(USDC_MINT, AUTHORITY)
            .at(CALLER_USDC)
            .amount(USDC_IN),
    );
    test.add(TokenAccount::new(ASSET_MINT, AUTHORITY).at(CALLER_ASSET));
    // `AUTHORITY` deployed the router, so it is the upgrade authority and the
    // only wallet that can create the router config.
    add_program_data(test, AUTHORITY);

    test.send(InitializeRouterInstruction {
        authority: AUTHORITY,
        usdc_mint: USDC_MINT,
        program_data: program_data_address(),
    })
    .succeeds();
    test.send(SetRateInstruction {
        authority: AUTHORITY,
        asset_mint: ASSET_MINT,
        usdc_mint: USDC_MINT,
        usdc_per_token: RATE,
    })
    .succeeds();
    test.send(SwapUsdcForAssetInstruction {
        caller: AUTHORITY,
        asset_rate: rate,
        usdc_mint: USDC_MINT,
        asset_mint: ASSET_MINT,
        caller_usdc_account: CALLER_USDC,
        caller_asset_account: CALLER_ASSET,
        usdc_amount_in: USDC_IN,
        minimum_asset_out: ASSET_OUT,
    })
    .succeeds()
    // Caller paid all USDC and received the minted asset; the treasury holds
    // the USDC.
    .has_tokens(CALLER_USDC, 0)
    .has_tokens(CALLER_ASSET, ASSET_OUT)
    .has_tokens(treasury, USDC_IN);
}
