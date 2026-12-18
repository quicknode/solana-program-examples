//! Integration tests, on `quasar-test`. Most scenarios drive the program
//! through the `harness` builders below. The scenarios that must move the
//! slot and the Clock's timestamp independently (interest accrues on the
//! timestamp, price freshness is counted in slots) set the runtime's sysvars
//! directly and build raw instructions; see `clock_warp` at the bottom.
//!
//! The program's `.so` is read from `target/deploy`, so run `quasar build`
//! before these tests.

use {
    harness::*,
    quasar_lang::client::{AccountMeta, Instruction},
    quasar_lending::{
        constants::{BORROW_RATE_CEILING_BPS, BPS_DENOMINATOR, FIXED_POINT_SCALE},
        error::LendingError,
        state::{
            LendingMarket, LiquidityVaultPda, Obligation, ObligationVaultPda, Reserve, ShareMintPda,
        },
    },
    quasar_test::Test,
};

// Prices are passed as `mantissa * 10^-18`, the program's fixed-point scale.
const EXP: i32 = -18;
fn dollars(whole: u64) -> i128 {
    (whole as i128) * 1_000_000_000_000_000_000
}
fn cents(amount: u64) -> i128 {
    (amount as i128) * 10_000_000_000_000_000
}

/// Basis points of the price a reserve accepts as a confidence band under
/// `initialize_reserve`: 1%.
const DEFAULT_MAX_CONFIDENCE_BPS: u16 = 100;

/// A confidence band of 0.1% of the price, in the mantissa's units: a tenth
/// of what `initialize_reserve` allows, so a price published with it is
/// accepted.
fn narrow_band(price_mantissa: i128) -> u64 {
    u64::try_from(price_mantissa / 1_000).expect("band fits the feed's u64 confidence")
}

/// The widest confidence band `max_confidence_bps` lets a reserve value
/// `price_mantissa` against: `price * max_confidence_bps / 10_000`, exact for
/// the prices the tests use.
fn widest_accepted_band(price_mantissa: i128, max_confidence_bps: u16) -> u64 {
    let band = price_mantissa * max_confidence_bps as i128 / BPS_DENOMINATOR as i128;
    u64::try_from(band).expect("band fits the feed's u64 confidence")
}

const DECIMALS: u8 = 6;
const UNIT: u64 = 1_000_000; // 1 token at 6 decimals

/// A tenth of a 365-day year, in seconds: long enough for interest to show.
const TENTH_OF_A_YEAR: i64 = quasar_lending::constants::SECONDS_PER_YEAR as i64 / 10;

// Deterministic addresses.
const OWNER: Pubkey = Pubkey::new_from_array([1; 32]);
const SUPPLIER: Pubkey = Pubkey::new_from_array([2; 32]);
const BORROWER: Pubkey = Pubkey::new_from_array([3; 32]);
const LIQUIDATOR: Pubkey = Pubkey::new_from_array([4; 32]);
const COLLATERAL_MINT: Pubkey = Pubkey::new_from_array([5; 32]);
const BORROW_MINT: Pubkey = Pubkey::new_from_array([6; 32]);
const QUOTE_MINT: Pubkey = Pubkey::new_from_array([7; 32]);
const ATTACKER: Pubkey = Pubkey::new_from_array([8; 32]);
const VICTIM: Pubkey = Pubkey::new_from_array([9; 32]);
// Token accounts.
const SUPPLIER_BORROW: Pubkey = Pubkey::new_from_array([10; 32]);
const SUPPLIER_BORROW_SHARE: Pubkey = Pubkey::new_from_array([11; 32]);
const BORROWER_COLLATERAL: Pubkey = Pubkey::new_from_array([12; 32]);
const BORROWER_COLLATERAL_SHARE: Pubkey = Pubkey::new_from_array([13; 32]);
const BORROWER_BORROW: Pubkey = Pubkey::new_from_array([14; 32]);
const LIQUIDATOR_BORROW: Pubkey = Pubkey::new_from_array([15; 32]);
const LIQUIDATOR_COLLATERAL_SHARE: Pubkey = Pubkey::new_from_array([16; 32]);
const OWNER_BORROW: Pubkey = Pubkey::new_from_array([17; 32]);
const OWNER_COLLATERAL: Pubkey = Pubkey::new_from_array([18; 32]);
const OWNER_COLLATERAL_SHARE: Pubkey = Pubkey::new_from_array([19; 32]);
const OWNER_BORROW_SHARE: Pubkey = Pubkey::new_from_array([20; 32]);
const ATTACKER_BORROW: Pubkey = Pubkey::new_from_array([21; 32]);
const ATTACKER_BORROW_SHARE: Pubkey = Pubkey::new_from_array([22; 32]);
const ATTACKER_COLLATERAL: Pubkey = Pubkey::new_from_array([23; 32]);
const ATTACKER_COLLATERAL_SHARE: Pubkey = Pubkey::new_from_array([24; 32]);
const VICTIM_BORROW: Pubkey = Pubkey::new_from_array([25; 32]);
const VICTIM_BORROW_SHARE: Pubkey = Pubkey::new_from_array([26; 32]);
/// The supplier who runs the deposit-and-redeem round trips.
const TRIPPER: Pubkey = Pubkey::new_from_array([27; 32]);
const TRIPPER_BORROW: Pubkey = Pubkey::new_from_array([28; 32]);
const TRIPPER_BORROW_SHARE: Pubkey = Pubkey::new_from_array([29; 32]);
/// One deposit-and-redeem round trip's size: it does not divide the exchange
/// rate evenly once interest has accrued, so every trip rounds somewhere.
const ROUND_TRIP_AMOUNT: u64 = 777_777_777;
/// The round-tripper is funded with more than one deposit's worth, so a trip
/// that loses dust leaves enough for the next deposit of the full amount.
const ROUND_TRIP_FUNDING: u64 = 2 * ROUND_TRIP_AMOUNT;
/// What the market owner deposits to open each reserve: the smallest first
/// deposit that clears the withheld minimum, minting the owner one share.
const OPENING_DEPOSIT: u64 = quasar_lending::constants::MINIMUM_SHARES + 1;
// Per-owner market index this market is seeded from (owner's market 0).
const MARKET_ID: u64 = 0;

/// Every PDA the scenarios touch, derived from the typed seeds.
struct Pdas {
    market: Pubkey,
    collateral_reserve: Pubkey,
    collateral_vault: Pubkey,
    collateral_share_mint: Pubkey,
    collateral_price: Pubkey,
    borrow_reserve: Pubkey,
    borrow_vault: Pubkey,
    borrow_share_mint: Pubkey,
    borrow_price: Pubkey,
    obligation: Pubkey,
}

fn pdas(test: &Test) -> Pdas {
    let market = test.derive_pda(LendingMarket::seeds(&MARKET_ID));
    let collateral_reserve = test.derive_pda(Reserve::seeds(&market, &COLLATERAL_MINT));
    let borrow_reserve = test.derive_pda(Reserve::seeds(&market, &BORROW_MINT));
    Pdas {
        market,
        collateral_reserve,
        collateral_vault: test.derive_pda(LiquidityVaultPda::seeds(&collateral_reserve)),
        collateral_share_mint: test.derive_pda(ShareMintPda::seeds(&collateral_reserve)),
        // Feed PDAs are seeded by (market, mint) — scoped to the market, not
        // to any individual.
        collateral_price: test.derive_pda(quasar_lending::state::PriceFeed::seeds(
            &market,
            &COLLATERAL_MINT,
        )),
        borrow_reserve,
        borrow_vault: test.derive_pda(LiquidityVaultPda::seeds(&borrow_reserve)),
        borrow_share_mint: test.derive_pda(ShareMintPda::seeds(&borrow_reserve)),
        borrow_price: test.derive_pda(quasar_lending::state::PriceFeed::seeds(
            &market,
            &BORROW_MINT,
        )),
        obligation: test.derive_pda(Obligation::seeds(&market, &BORROWER)),
    }
}

/// Wallets, mints, and funded user token accounts (mirrors the low-level
/// harness's world).
fn base_world(test: &mut Test) -> Pdas {
    let w = pdas(test);
    for wallet in [OWNER, SUPPLIER, BORROWER, LIQUIDATOR, TRIPPER] {
        test.add(Wallet::new().at(wallet));
    }
    for the_mint in [COLLATERAL_MINT, BORROW_MINT, QUOTE_MINT] {
        test.add(
            Mint::new(OWNER)
                .at(the_mint)
                .supply(1_000_000_000_000)
                .decimals(DECIMALS),
        );
    }
    test.add(
        TokenAccount::new(BORROW_MINT, SUPPLIER)
            .at(SUPPLIER_BORROW)
            .amount(1_000 * UNIT),
    );
    test.add(TokenAccount::new(w.borrow_share_mint, SUPPLIER).at(SUPPLIER_BORROW_SHARE));
    test.add(
        TokenAccount::new(COLLATERAL_MINT, BORROWER)
            .at(BORROWER_COLLATERAL)
            .amount(1_000 * UNIT),
    );
    test.add(TokenAccount::new(w.collateral_share_mint, BORROWER).at(BORROWER_COLLATERAL_SHARE));
    test.add(TokenAccount::new(BORROW_MINT, BORROWER).at(BORROWER_BORROW));
    test.add(
        TokenAccount::new(BORROW_MINT, LIQUIDATOR)
            .at(LIQUIDATOR_BORROW)
            .amount(1_000 * UNIT),
    );
    test.add(
        TokenAccount::new(w.collateral_share_mint, LIQUIDATOR).at(LIQUIDATOR_COLLATERAL_SHARE),
    );
    // The owner's opening deposits come from these; once they are made,
    // `OWNER_BORROW` is empty again and receives collected program fees.
    test.add(
        TokenAccount::new(BORROW_MINT, OWNER)
            .at(OWNER_BORROW)
            .amount(OPENING_DEPOSIT),
    );
    test.add(TokenAccount::new(w.borrow_share_mint, OWNER).at(OWNER_BORROW_SHARE));
    test.add(
        TokenAccount::new(COLLATERAL_MINT, OWNER)
            .at(OWNER_COLLATERAL)
            .amount(OPENING_DEPOSIT),
    );
    test.add(TokenAccount::new(w.collateral_share_mint, OWNER).at(OWNER_COLLATERAL_SHARE));
    test.add(
        TokenAccount::new(BORROW_MINT, TRIPPER)
            .at(TRIPPER_BORROW)
            .amount(ROUND_TRIP_FUNDING),
    );
    test.add(TokenAccount::new(w.borrow_share_mint, TRIPPER).at(TRIPPER_BORROW_SHARE));
    w
}

/// Publish a price for `the_mint` with a narrow confidence band, one the
/// default reserve config accepts.
fn set_price(test: &mut Test, w: &Pdas, the_mint: Pubkey, mantissa: i128) {
    set_price_with_confidence(test, w, the_mint, mantissa, narrow_band(mantissa));
}

/// Publish a price for `the_mint` with the given confidence band, in the
/// mantissa's units.
fn set_price_with_confidence(
    test: &mut Test,
    w: &Pdas,
    the_mint: Pubkey,
    mantissa: i128,
    confidence: u64,
) {
    test.send(SetPriceInstruction {
        owner: OWNER,
        lending_market: w.market,
        mint: the_mint,
        price_mantissa: mantissa,
        exponent: EXP,
        confidence,
    })
    .succeeds();
}

/// Create a reserve with the default config and a 1% confidence limit on its
/// price feed.
fn initialize_reserve(test: &mut Test, w: &Pdas, the_mint: Pubkey) {
    initialize_reserve_with_confidence_limit(test, w, the_mint, DEFAULT_MAX_CONFIDENCE_BPS)
        .succeeds();
}

/// Create a reserve with the default config and the given confidence limit:
/// 75% LTV, 80% liquidation threshold, 5% bonus, 50% close factor, 10%
/// reserve factor, kink 80%, 2% / 20% / 150% APR curve.
fn initialize_reserve_with_confidence_limit<'t>(
    test: &'t mut Test,
    w: &Pdas,
    the_mint: Pubkey,
    max_confidence_bps: u16,
) -> Outcome<'t> {
    test.send(InitializeReserveInstruction {
        owner: OWNER,
        lending_market: w.market,
        liquidity_mint: the_mint,
        loan_to_value_bps: 7_500,
        liquidation_threshold_bps: 8_000,
        liquidation_bonus_bps: 500,
        close_factor_bps: 5_000,
        reserve_factor_bps: 1_000,
        optimal_utilization_bps: 8_000,
        min_borrow_rate_bps: 200,
        optimal_borrow_rate_bps: 2_000,
        max_borrow_rate_bps: 15_000,
        max_confidence_bps,
    })
}

/// Initialize a reserve with the default risk limits and the rate curve
/// `min`/`optimal`/`max`.
fn initialize_reserve_with_curve<'t>(
    test: &'t mut Test,
    w: &Pdas,
    the_mint: Pubkey,
    min_borrow_rate_bps: u16,
    optimal_borrow_rate_bps: u16,
    max_borrow_rate_bps: u16,
) -> Outcome<'t> {
    test.send(InitializeReserveInstruction {
        owner: OWNER,
        lending_market: w.market,
        liquidity_mint: the_mint,
        loan_to_value_bps: 7_500,
        liquidation_threshold_bps: 8_000,
        liquidation_bonus_bps: 500,
        close_factor_bps: 5_000,
        reserve_factor_bps: 1_000,
        optimal_utilization_bps: 8_000,
        min_borrow_rate_bps,
        optimal_borrow_rate_bps,
        max_borrow_rate_bps,
        max_confidence_bps: DEFAULT_MAX_CONFIDENCE_BPS,
    })
}

/// Initialize a reserve with the default config but the liquidation threshold
/// and bonus `liquidation_threshold_bps` and `liquidation_bonus_bps`.
fn initialize_reserve_with_threshold_and_bonus<'t>(
    test: &'t mut Test,
    w: &Pdas,
    the_mint: Pubkey,
    liquidation_threshold_bps: u16,
    liquidation_bonus_bps: u16,
) -> Outcome<'t> {
    test.send(InitializeReserveInstruction {
        owner: OWNER,
        lending_market: w.market,
        liquidity_mint: the_mint,
        loan_to_value_bps: 7_500,
        liquidation_threshold_bps,
        liquidation_bonus_bps,
        close_factor_bps: 5_000,
        reserve_factor_bps: 1_000,
        optimal_utilization_bps: 8_000,
        min_borrow_rate_bps: 200,
        optimal_borrow_rate_bps: 2_000,
        max_borrow_rate_bps: 15_000,
        max_confidence_bps: DEFAULT_MAX_CONFIDENCE_BPS,
    })
}

/// Create the market and both reserves, then open each reserve with the
/// owner's deposit so the withheld minimum is in place and later deposits mint
/// shares one-for-one until interest accrues.
fn setup_markets(test: &mut Test, w: &Pdas) {
    setup_empty_markets(test, w);
    test.send(DepositReserveLiquidityInstruction {
        supplier: OWNER,
        reserve: w.collateral_reserve,
        liquidity_mint: COLLATERAL_MINT,
        liquidity_vault: w.collateral_vault,
        share_mint: w.collateral_share_mint,
        supplier_liquidity: OWNER_COLLATERAL,
        supplier_share: OWNER_COLLATERAL_SHARE,
        amount: OPENING_DEPOSIT,
    })
    .succeeds();
    test.send(DepositReserveLiquidityInstruction {
        supplier: OWNER,
        reserve: w.borrow_reserve,
        liquidity_mint: BORROW_MINT,
        liquidity_vault: w.borrow_vault,
        share_mint: w.borrow_share_mint,
        supplier_liquidity: OWNER_BORROW,
        supplier_share: OWNER_BORROW_SHARE,
        amount: OPENING_DEPOSIT,
    })
    .succeeds();
}

/// Create the market and both reserves with no deposits, for tests of the
/// first deposit itself.
fn setup_empty_markets(test: &mut Test, w: &Pdas) {
    test.send(InitializeLendingMarketInstruction {
        owner: OWNER,
        quote_mint: QUOTE_MINT,
        market_id: MARKET_ID,
    })
    .succeeds();
    set_price(test, w, COLLATERAL_MINT, dollars(1));
    set_price(test, w, BORROW_MINT, dollars(1));
    initialize_reserve(test, w, COLLATERAL_MINT);
    initialize_reserve(test, w, BORROW_MINT);
}

fn deposit_borrow_side<'t>(test: &'t mut Test, w: &Pdas, amount: u64) -> Outcome<'t> {
    deposit_borrow_side_as(
        test,
        w,
        SUPPLIER,
        SUPPLIER_BORROW,
        SUPPLIER_BORROW_SHARE,
        amount,
    )
}

/// `supplier` deposits `amount` into the borrow reserve from
/// `supplier_liquidity`, receiving shares in `supplier_share`.
fn deposit_borrow_side_as<'t>(
    test: &'t mut Test,
    w: &Pdas,
    supplier: Pubkey,
    supplier_liquidity: Pubkey,
    supplier_share: Pubkey,
    amount: u64,
) -> Outcome<'t> {
    test.send(DepositReserveLiquidityInstruction {
        supplier,
        reserve: w.borrow_reserve,
        liquidity_mint: BORROW_MINT,
        liquidity_vault: w.borrow_vault,
        share_mint: w.borrow_share_mint,
        supplier_liquidity,
        supplier_share,
        amount,
    })
}

fn deposit_collateral_side<'t>(test: &'t mut Test, w: &Pdas, amount: u64) -> Outcome<'t> {
    test.send(DepositReserveLiquidityInstruction {
        supplier: BORROWER,
        reserve: w.collateral_reserve,
        liquidity_mint: COLLATERAL_MINT,
        liquidity_vault: w.collateral_vault,
        share_mint: w.collateral_share_mint,
        supplier_liquidity: BORROWER_COLLATERAL,
        supplier_share: BORROWER_COLLATERAL_SHARE,
        amount,
    })
}

fn redeem<'t>(test: &'t mut Test, w: &Pdas, shares: u64) -> Outcome<'t> {
    redeem_as(
        test,
        w,
        SUPPLIER,
        SUPPLIER_BORROW,
        SUPPLIER_BORROW_SHARE,
        shares,
    )
}

/// `supplier` redeems `shares` of the borrow reserve from `supplier_share`,
/// receiving liquidity in `supplier_liquidity`.
fn redeem_as<'t>(
    test: &'t mut Test,
    w: &Pdas,
    supplier: Pubkey,
    supplier_liquidity: Pubkey,
    supplier_share: Pubkey,
    shares: u64,
) -> Outcome<'t> {
    test.send(RedeemReserveCollateralInstruction {
        supplier,
        reserve: w.borrow_reserve,
        liquidity_mint: BORROW_MINT,
        liquidity_vault: w.borrow_vault,
        share_mint: w.borrow_share_mint,
        supplier_liquidity,
        supplier_share,
        shares,
    })
}

fn borrow<'t>(test: &'t mut Test, w: &Pdas, amount: u64) -> Outcome<'t> {
    test.send(BorrowObligationLiquidityInstruction {
        owner: BORROWER,
        lending_market: w.market,
        collateral_reserve: w.collateral_reserve,
        collateral_price: w.collateral_price,
        borrow_reserve: w.borrow_reserve,
        borrow_price: w.borrow_price,
        liquidity_mint: BORROW_MINT,
        liquidity_vault: w.borrow_vault,
        owner_liquidity: BORROWER_BORROW,
        amount,
    })
}

fn repay<'t>(test: &'t mut Test, w: &Pdas, amount: u64) -> Outcome<'t> {
    test.send(RepayObligationLiquidityInstruction {
        repayer: BORROWER,
        obligation: w.obligation,
        borrow_reserve: w.borrow_reserve,
        liquidity_mint: BORROW_MINT,
        liquidity_vault: w.borrow_vault,
        repayer_liquidity: BORROWER_BORROW,
        amount,
    })
}

/// The borrower withdraws `shares` of posted collateral. The borrow reserve
/// and its feed are passed either way; the handler reads them only when the
/// obligation has debt.
fn withdraw<'t>(test: &'t mut Test, w: &Pdas, shares: u64) -> Outcome<'t> {
    test.send(WithdrawObligationCollateralInstruction {
        owner: BORROWER,
        lending_market: w.market,
        collateral_reserve: w.collateral_reserve,
        collateral_price: w.collateral_price,
        share_mint: w.collateral_share_mint,
        borrow_reserve: w.borrow_reserve,
        borrow_price: w.borrow_price,
        owner_share: BORROWER_COLLATERAL_SHARE,
        shares,
    })
}

/// The borrower closes their obligation, taking its rent.
fn close_obligation<'t>(test: &'t mut Test, w: &Pdas) -> Outcome<'t> {
    test.send(CloseObligationInstruction {
        owner: BORROWER,
        lending_market: w.market,
    })
}

fn liquidate<'t>(test: &'t mut Test, w: &Pdas, amount: u64) -> Outcome<'t> {
    liquidate_as(
        test,
        w,
        LIQUIDATOR,
        LIQUIDATOR_BORROW,
        LIQUIDATOR_COLLATERAL_SHARE,
        amount,
    )
}

/// `liquidator` repays from `liquidator_liquidity` and receives the seized
/// shares in `liquidator_collateral`.
fn liquidate_as<'t>(
    test: &'t mut Test,
    w: &Pdas,
    liquidator: Pubkey,
    liquidator_liquidity: Pubkey,
    liquidator_collateral: Pubkey,
    amount: u64,
) -> Outcome<'t> {
    test.send(LiquidateObligationInstruction {
        liquidator,
        obligation: w.obligation,
        lending_market: w.market,
        collateral_reserve: w.collateral_reserve,
        collateral_price: w.collateral_price,
        share_mint: w.collateral_share_mint,
        liquidator_collateral,
        borrow_reserve: w.borrow_reserve,
        borrow_price: w.borrow_price,
        liquidity_mint: BORROW_MINT,
        liquidity_vault: w.borrow_vault,
        liquidator_liquidity,
        amount,
    })
}

/// Supplier funds the borrow reserve; borrower posts 1000 units of collateral.
fn bootstrap_position(test: &mut Test, w: &Pdas) {
    setup_markets(test, w);
    deposit_borrow_side(test, w, 1_000 * UNIT).succeeds();
    deposit_collateral_side(test, w, 1_000 * UNIT).succeeds();
    test.send(InitializeObligationInstruction {
        owner: BORROWER,
        lending_market: w.market,
    })
    .succeeds();
    test.send(DepositObligationCollateralInstruction {
        owner: BORROWER,
        lending_market: w.market,
        reserve: w.collateral_reserve,
        share_mint: w.collateral_share_mint,
        owner_share: BORROWER_COLLATERAL_SHARE,
        shares: 1_000 * UNIT,
    })
    .succeeds();
}

#[test]
fn supply_mints_shares_one_to_one_and_redeem_returns_liquidity() {
    let test = &mut new_test();
    let w = base_world(test);
    setup_markets(test, &w);

    deposit_borrow_side(test, &w, 1_000 * UNIT)
        .succeeds()
        // First deposit mints 1:1.
        .has_tokens(SUPPLIER_BORROW_SHARE, 1_000 * UNIT)
        .has_tokens(SUPPLIER_BORROW, 0);

    redeem(test, &w, 1_000 * UNIT)
        .succeeds()
        // Redeem returns liquidity.
        .has_tokens(SUPPLIER_BORROW, 1_000 * UNIT)
        .has_tokens(SUPPLIER_BORROW_SHARE, 0);
}

/// The first deposit into a reserve mints one share per unit, less the
/// `MINIMUM_SHARES` withheld. Those shares belong to nobody, so even as the
/// only supplier the depositor gets back their deposit less the minimum, and
/// the minimum's liquidity stays in the pool.
#[test]
fn first_deposit_withholds_the_minimum() {
    let test = &mut new_test();
    let w = base_world(test);
    setup_empty_markets(test, &w);
    let minimum = quasar_lending::constants::MINIMUM_SHARES;

    deposit_borrow_side(test, &w, 1_000 * UNIT)
        .succeeds()
        .has_tokens(SUPPLIER_BORROW_SHARE, 1_000 * UNIT - minimum);

    redeem(test, &w, 1_000 * UNIT - minimum)
        .succeeds()
        .has_tokens(SUPPLIER_BORROW, 1_000 * UNIT - minimum)
        .has_tokens(SUPPLIER_BORROW_SHARE, 0);
}

/// A first deposit no larger than the minimum would mint nothing, so it is
/// refused.
#[test]
fn first_deposit_must_exceed_the_minimum() {
    let test = &mut new_test();
    let w = base_world(test);
    setup_empty_markets(test, &w);
    // A first deposit of only the minimum mints nothing and is refused.
    deposit_borrow_side(test, &w, quasar_lending::constants::MINIMUM_SHARES)
        .fails_with(LendingError::DepositTooSmall);
}

#[test]
fn borrow_up_to_ltv_succeeds_and_beyond_fails() {
    let test = &mut new_test();
    let w = base_world(test);
    bootstrap_position(test, &w);

    // $1000 collateral, 75% LTV => borrow up to 750 units of the $1 borrow token.
    borrow(test, &w, 750 * UNIT)
        .succeeds()
        .has_tokens(BORROWER_BORROW, 750 * UNIT);

    // One unit more exceeds the allowed borrow value.
    borrow(test, &w, UNIT).fails_with(LendingError::BorrowTooLarge);
}

/// An obligation's debt and collateral are in different reserves.
/// `borrow_obligation_liquidity` and `liquidate_obligation` each take the
/// collateral reserve and the borrow reserve as two writable accounts, and one
/// account cannot be loaded as both, so a borrow that names the collateral
/// reserve on both sides fails before the handler runs and moves nothing.
#[test]
fn borrow_from_the_collateral_reserve_is_refused() {
    let test = &mut new_test();
    let w = base_world(test);
    bootstrap_position(test, &w);
    let vault_before = test.tokens(w.collateral_vault);
    let borrower_before = test.tokens(BORROWER_COLLATERAL);

    let outcome = test.send(BorrowObligationLiquidityInstruction {
        owner: BORROWER,
        lending_market: w.market,
        collateral_reserve: w.collateral_reserve,
        collateral_price: w.collateral_price,
        borrow_reserve: w.collateral_reserve,
        borrow_price: w.collateral_price,
        liquidity_mint: COLLATERAL_MINT,
        liquidity_vault: w.collateral_vault,
        owner_liquidity: BORROWER_COLLATERAL,
        // Inside the 75% loan-to-value limit on 1,000 units of collateral.
        amount: 500 * UNIT,
    });
    assert!(outcome.is_err());

    assert_eq!(test.tokens(w.collateral_vault), vault_before);
    assert_eq!(test.tokens(BORROWER_COLLATERAL), borrower_before);
    let obligation = test.read::<Obligation>(&w.obligation);
    assert_eq!(obligation.borrowed_principal, 0);
    assert_eq!(
        obligation.borrow_reserve,
        quasar_lang::prelude::Address::default()
    );

    // The same amount from the other reserve goes through.
    borrow(test, &w, 500 * UNIT)
        .succeeds()
        .has_tokens(BORROWER_BORROW, 500 * UNIT);
}

/// A price the oracle is unsure of is no price to lend against. The borrow
/// handler reads the collateral feed first, so the band is refused there,
/// before the borrowed token is priced; once the publisher posts a narrow
/// band again the same borrow goes through.
#[test]
fn borrow_against_collateral_priced_with_a_wide_band_is_rejected() {
    let test = &mut new_test();
    let w = base_world(test);
    bootstrap_position(test, &w);

    // Twice the band the reserve allows.
    let wide_band = 2 * widest_accepted_band(dollars(1), DEFAULT_MAX_CONFIDENCE_BPS);
    set_price_with_confidence(test, &w, COLLATERAL_MINT, dollars(1), wide_band);
    // The collateral cannot be valued against a price the oracle is unsure of.
    borrow(test, &w, 100 * UNIT).fails_with(LendingError::OracleConfidenceTooWide);

    set_price(test, &w, COLLATERAL_MINT, dollars(1));
    set_price(test, &w, BORROW_MINT, dollars(1));
    borrow(test, &w, 100 * UNIT)
        .succeeds()
        .has_tokens(BORROWER_BORROW, 100 * UNIT);
}

/// The borrowed token's feed is read by the same handler, which applies the
/// borrow reserve's limit, so a wide band on that side is refused too.
#[test]
fn borrow_of_a_token_priced_with_a_wide_band_is_rejected() {
    let test = &mut new_test();
    let w = base_world(test);
    bootstrap_position(test, &w);

    let wide_band = 2 * widest_accepted_band(dollars(1), DEFAULT_MAX_CONFIDENCE_BPS);
    set_price_with_confidence(test, &w, BORROW_MINT, dollars(1), wide_band);
    borrow(test, &w, 100 * UNIT).fails_with(LendingError::OracleConfidenceTooWide);
}

/// The limit is inclusive: a band of exactly `max_confidence_bps` of the
/// price is accepted, and one unit wider is refused. At $1.23 the 1% limit is
/// 12,300,000,000,000,000 in the mantissa's units, with no rounding to hide
/// behind.
#[test]
fn confidence_band_at_the_limit_passes_and_one_unit_over_fails() {
    let test = &mut new_test();
    let w = base_world(test);
    bootstrap_position(test, &w);
    let price = cents(123);
    let limit = widest_accepted_band(price, DEFAULT_MAX_CONFIDENCE_BPS);
    assert_eq!(limit, 12_300_000_000_000_000);

    set_price_with_confidence(test, &w, COLLATERAL_MINT, price, limit + 1);
    // One unit past the limit must be refused.
    borrow(test, &w, 100 * UNIT).fails_with(LendingError::OracleConfidenceTooWide);

    set_price_with_confidence(test, &w, COLLATERAL_MINT, price, limit);
    set_price_with_confidence(test, &w, BORROW_MINT, dollars(1), narrow_band(dollars(1)));
    borrow(test, &w, 100 * UNIT)
        .succeeds()
        .has_tokens(BORROWER_BORROW, 100 * UNIT);
}

/// The confidence limit is a fraction of the price, so it cannot exceed 100%.
/// This port has no `update_reserve_config`, so the limit is checked where the
/// config is set, in `initialize_reserve`.
#[test]
fn rejects_confidence_limit_wider_than_the_price() {
    let test = &mut new_test();
    let w = base_world(test);
    test.send(InitializeLendingMarketInstruction {
        owner: OWNER,
        quote_mint: QUOTE_MINT,
        market_id: MARKET_ID,
    })
    .succeeds();
    set_price(test, &w, COLLATERAL_MINT, dollars(1));

    // A confidence limit above 100% of the price must be rejected.
    initialize_reserve_with_confidence_limit(test, &w, COLLATERAL_MINT, 10_001)
        .fails_with(LendingError::InvalidConfig);

    initialize_reserve_with_confidence_limit(test, &w, COLLATERAL_MINT, 10_000).succeeds();
    let reserve = test.read::<Reserve>(&w.collateral_reserve);
    assert_eq!(reserve.max_confidence_bps, 10_000);
}

/// A zero limit admits only a band of zero, which no live feed reports, so
/// the reserve could never be valued: the config is rejected rather than
/// freezing every obligation that holds the asset.
#[test]
fn rejects_zero_confidence_limit() {
    let test = &mut new_test();
    let w = base_world(test);
    test.send(InitializeLendingMarketInstruction {
        owner: OWNER,
        quote_mint: QUOTE_MINT,
        market_id: MARKET_ID,
    })
    .succeeds();
    set_price(test, &w, COLLATERAL_MINT, dollars(1));

    // A zero confidence limit must be rejected.
    initialize_reserve_with_confidence_limit(test, &w, COLLATERAL_MINT, 0)
        .fails_with(LendingError::InvalidConfig);

    initialize_reserve_with_confidence_limit(test, &w, COLLATERAL_MINT, 1).succeeds();
    let reserve = test.read::<Reserve>(&w.collateral_reserve);
    assert_eq!(reserve.max_confidence_bps, 1);
}

/// No rate on the curve may exceed the 300% a year ceiling. Each of `min`,
/// `optimal` and `max` is tried one past it on its own, with the other two
/// inside the ceiling, and each is refused at creation, the only place this
/// port sets a config. For `min` and `optimal` the curve is then misordered as
/// well, and the ceiling check runs first, so each case returns
/// `BorrowRateAboveCeiling` only through its own field's clause.
#[test]
fn rejects_borrow_rate_above_ceiling_at_initialize() {
    let test = &mut new_test();
    let w = base_world(test);
    test.send(InitializeLendingMarketInstruction {
        owner: OWNER,
        quote_mint: QUOTE_MINT,
        market_id: MARKET_ID,
    })
    .succeeds();
    set_price(test, &w, COLLATERAL_MINT, dollars(1));

    let above = BORROW_RATE_CEILING_BPS + 1;
    for (min, optimal, max) in [
        (above, 2_000, 15_000),
        (200, above, 15_000),
        (200, 2_000, above),
    ] {
        initialize_reserve_with_curve(test, &w, COLLATERAL_MINT, min, optimal, max)
            .fails_with(LendingError::BorrowRateAboveCeiling);
    }
}

/// A rate exactly at the ceiling is accepted.
#[test]
fn accepts_borrow_rate_at_ceiling() {
    let test = &mut new_test();
    let w = base_world(test);
    test.send(InitializeLendingMarketInstruction {
        owner: OWNER,
        quote_mint: QUOTE_MINT,
        market_id: MARKET_ID,
    })
    .succeeds();
    set_price(test, &w, COLLATERAL_MINT, dollars(1));

    initialize_reserve_with_curve(
        test,
        &w,
        COLLATERAL_MINT,
        BORROW_RATE_CEILING_BPS,
        BORROW_RATE_CEILING_BPS,
        BORROW_RATE_CEILING_BPS,
    )
    .succeeds();
    let reserve = test.read::<Reserve>(&w.collateral_reserve);
    assert_eq!(reserve.min_borrow_rate_bps, BORROW_RATE_CEILING_BPS);
    assert_eq!(reserve.optimal_borrow_rate_bps, BORROW_RATE_CEILING_BPS);
    assert_eq!(reserve.max_borrow_rate_bps, BORROW_RATE_CEILING_BPS);
}

/// A reserve cannot be created with a threshold so high that a liquidation at
/// it could not pay the bonus from the collateral, whether the bonus or the
/// threshold crosses the bound: 8,000 x 12,501 and 9,524 x 10,500 are each
/// past 10,000 x 10,000.
#[test]
fn rejects_unpayable_liquidation_bonus_at_initialize() {
    let test = &mut new_test();
    let w = base_world(test);
    test.send(InitializeLendingMarketInstruction {
        owner: OWNER,
        quote_mint: QUOTE_MINT,
        market_id: MARKET_ID,
    })
    .succeeds();
    set_price(test, &w, COLLATERAL_MINT, dollars(1));

    for (threshold, bonus) in [(8_000, 2_501), (9_524, 500)] {
        initialize_reserve_with_threshold_and_bonus(test, &w, COLLATERAL_MINT, threshold, bonus)
            .fails_with(LendingError::LiquidationBonusUnpayable);
    }
}

/// A threshold and bonus exactly at the bound are accepted: 8,000 x 12,500 is
/// exactly 100,000,000, and 9,523 is the highest threshold a 5% bonus allows
/// (9,523 x 10,500 is 99,991,500).
#[test]
fn accepts_liquidation_bonus_at_the_bound() {
    let test = &mut new_test();
    let w = base_world(test);
    test.send(InitializeLendingMarketInstruction {
        owner: OWNER,
        quote_mint: QUOTE_MINT,
        market_id: MARKET_ID,
    })
    .succeeds();
    set_price(test, &w, COLLATERAL_MINT, dollars(1));
    set_price(test, &w, BORROW_MINT, dollars(1));

    initialize_reserve_with_threshold_and_bonus(test, &w, COLLATERAL_MINT, 8_000, 2_500).succeeds();
    let reserve = test.read::<Reserve>(&w.collateral_reserve);
    assert_eq!(reserve.liquidation_threshold_bps, 8_000);
    assert_eq!(reserve.liquidation_bonus_bps, 2_500);

    initialize_reserve_with_threshold_and_bonus(test, &w, BORROW_MINT, 9_523, 500).succeeds();
    let reserve = test.read::<Reserve>(&w.borrow_reserve);
    assert_eq!(reserve.liquidation_threshold_bps, 9_523);
    assert_eq!(reserve.liquidation_bonus_bps, 500);
}

/// Deposits floor the shares minted and redemptions floor the liquidity paid
/// out, so a supplier who deposits and redeems over and over, at a size that
/// does not divide the exchange rate evenly, can never end up with more than
/// they started with. Interest accrues first so the rate is not one-to-one,
/// and the pool stays borrowed throughout so every trip rounds somewhere.
#[test]
fn deposit_redeem_round_trip_creates_no_value() {
    let test = &mut new_test();
    let w = base_world(test);
    bootstrap_position(test, &w);
    borrow(test, &w, 500 * UNIT).succeeds();

    // A tenth of a year passes. This port has no `refresh_reserve`: every
    // handler that reads a reserve accrues it first, and redeeming one share
    // is the smallest such call that needs no price.
    let last_accrual = test
        .read::<Reserve>(&w.borrow_reserve)
        .last_accrual_timestamp;
    test.warp_to_timestamp(last_accrual + TENTH_OF_A_YEAR);
    redeem(test, &w, 1).succeeds();
    assert!(
        test.read::<Reserve>(&w.borrow_reserve)
            .borrow_accumulation_factor
            > FIXED_POINT_SCALE
    );

    let round_trips = 50;
    for trip in 1..=round_trips {
        deposit_borrow_side_as(
            test,
            &w,
            TRIPPER,
            TRIPPER_BORROW,
            TRIPPER_BORROW_SHARE,
            ROUND_TRIP_AMOUNT,
        )
        .succeeds();
        let shares = test.tokens(TRIPPER_BORROW_SHARE);
        redeem_as(
            test,
            &w,
            TRIPPER,
            TRIPPER_BORROW,
            TRIPPER_BORROW_SHARE,
            shares,
        )
        .succeeds();

        assert!(
            test.tokens(TRIPPER_BORROW) <= ROUND_TRIP_FUNDING,
            "round trip {trip} returned more than was put in"
        );
    }
}

#[test]
fn repay_reduces_debt() {
    let test = &mut new_test();
    let w = base_world(test);
    bootstrap_position(test, &w);
    borrow(test, &w, 500 * UNIT).succeeds();

    // Borrower spent 200 of the 500 borrowed.
    repay(test, &w, 200 * UNIT)
        .succeeds()
        .has_tokens(BORROWER_BORROW, 300 * UNIT);
}

#[test]
fn unhealthy_position_is_liquidated_and_healthy_is_rejected() {
    let test = &mut new_test();
    let w = base_world(test);
    bootstrap_position(test, &w);
    borrow(test, &w, 700 * UNIT).succeeds();

    // Healthy at $1 collateral ($1000 * 80% = $800 threshold > $700 debt).
    liquidate(test, &w, 350 * UNIT).fails_with(LendingError::ObligationHealthy);

    // Collateral price halves to $0.50: $500 collateral, $400 threshold < $700 debt.
    set_price(test, &w, COLLATERAL_MINT, cents(50));

    liquidate(test, &w, 350 * UNIT)
        .succeeds()
        // Liquidator repaid 350 of the borrow token...
        .has_tokens(LIQUIDATOR_BORROW, 650 * UNIT);
    // ...and seized collateral share tokens.
    assert!(
        test.tokens(LIQUIDATOR_COLLATERAL_SHARE) > 0,
        "liquidator should receive seized collateral shares"
    );
}

/// Once the collateral is out, closing the obligation returns its rent to
/// the owner and the account is gone. quasar-test charges no transaction fee,
/// so the owner's balance rises by exactly the rent.
#[test]
fn close_obligation_returns_rent_to_owner() {
    let test = &mut new_test();
    let w = base_world(test);
    bootstrap_position(test, &w);
    withdraw(test, &w, 1_000 * UNIT)
        .succeeds()
        .has_tokens(BORROWER_COLLATERAL_SHARE, 1_000 * UNIT);
    assert_eq!(test.read::<Obligation>(&w.obligation).deposited_shares, 0);

    let rent = test.lamports(&w.obligation);
    assert!(rent > 0);
    let owner_before = test.lamports(&BORROWER);
    close_obligation(test, &w)
        .succeeds()
        .is_closed(w.obligation)
        .has_lamports(BORROWER, owner_before + rent);
}

/// An obligation still holding collateral cannot close: the shares would be
/// stranded in a vault whose authority no longer exists.
#[test]
fn close_obligation_with_collateral_is_refused() {
    let test = &mut new_test();
    let w = base_world(test);
    bootstrap_position(test, &w);
    close_obligation(test, &w).fails_with(LendingError::ObligationNotEmpty);
    assert_eq!(
        test.read::<Obligation>(&w.obligation).deposited_shares,
        1_000 * UNIT
    );
}

/// An obligation with debt cannot close: closing it would forgive the loan.
#[test]
fn close_obligation_with_debt_is_refused() {
    let test = &mut new_test();
    let w = base_world(test);
    bootstrap_position(test, &w);
    borrow(test, &w, 100 * UNIT).succeeds();
    close_obligation(test, &w).fails_with(LendingError::ObligationNotEmpty);
    assert!(test.read::<Obligation>(&w.obligation).borrowed_principal > 0);
}

/// The market owner sends their one collateral share straight to `vault`
/// with an SPL `transfer_checked` (instruction 12): a donation the program
/// never recorded. The vault holds the borrower's 1,000 units, plus this.
fn donate_owner_share(test: &mut Test, w: &Pdas, vault: Pubkey) {
    let mut data = vec![12u8];
    data.extend_from_slice(&1u64.to_le_bytes());
    data.push(DECIMALS);
    test.send(Instruction {
        program_id: SPL_TOKEN_PROGRAM_ID,
        accounts: vec![
            AccountMeta::new(OWNER_COLLATERAL_SHARE, false),
            AccountMeta::new_readonly(w.collateral_share_mint, false),
            AccountMeta::new(vault, false),
            AccountMeta::new_readonly(OWNER, true),
        ],
        data,
    })
    .succeeds()
    .has_tokens(vault, 1_000 * UNIT + 1);
}

/// The borrower's collateral vault for the collateral reserve.
fn collateral_vault(test: &Test, w: &Pdas) -> Pubkey {
    test.derive_pda(ObligationVaultPda::seeds(
        &w.collateral_reserve,
        &w.obligation,
    ))
}

/// A withdrawal that takes the last share closes the collateral vault and
/// returns its rent to the owner, who paid it when the first deposit created
/// the vault. quasar-test charges no transaction fee, so the owner's balance
/// rises by exactly the rent.
#[test]
fn full_withdraw_closes_the_vault_and_returns_its_rent() {
    let test = &mut new_test();
    let w = base_world(test);
    bootstrap_position(test, &w);
    let vault = collateral_vault(test, &w);
    let vault_rent = test.lamports(&vault);
    assert!(vault_rent > 0);
    let owner_before = test.lamports(&BORROWER);

    withdraw(test, &w, 1_000 * UNIT)
        .succeeds()
        .is_closed(vault)
        .has_lamports(BORROWER, owner_before + vault_rent)
        .has_tokens(BORROWER_COLLATERAL_SHARE, 1_000 * UNIT);
}

/// A withdrawal that leaves shares behind leaves the vault open.
#[test]
fn partial_withdraw_keeps_the_vault_open() {
    let test = &mut new_test();
    let w = base_world(test);
    bootstrap_position(test, &w);
    let vault = collateral_vault(test, &w);
    withdraw(test, &w, 400 * UNIT)
        .succeeds()
        .has_tokens(vault, 600 * UNIT)
        .has_tokens(BORROWER_COLLATERAL_SHARE, 400 * UNIT);
    assert_eq!(
        test.read::<Obligation>(&w.obligation).deposited_shares,
        600 * UNIT
    );
}

/// The deposit handler creates the vault with `init(idempotent)`, so posting
/// into the same reserve after a full withdrawal recreates it, and the
/// position works as before.
#[test]
fn redeposit_after_full_withdraw_recreates_the_vault() {
    let test = &mut new_test();
    let w = base_world(test);
    bootstrap_position(test, &w);
    let vault = collateral_vault(test, &w);
    withdraw(test, &w, 1_000 * UNIT).succeeds().is_closed(vault);

    test.send(DepositObligationCollateralInstruction {
        owner: BORROWER,
        lending_market: w.market,
        reserve: w.collateral_reserve,
        share_mint: w.collateral_share_mint,
        owner_share: BORROWER_COLLATERAL_SHARE,
        shares: 600 * UNIT,
    })
    .succeeds()
    .has_tokens(vault, 600 * UNIT);
    assert_eq!(
        test.read::<Obligation>(&w.obligation).deposited_shares,
        600 * UNIT
    );

    // The recreated vault backs a borrow like the first one did.
    borrow(test, &w, 100 * UNIT)
        .succeeds()
        .has_tokens(BORROWER_BORROW, 100 * UNIT);
}

/// Share tokens sent straight to a vault are not recorded in the obligation,
/// so they could otherwise leave it holding a balance when the last recorded
/// share comes out, and an account holding tokens cannot close. The emptying
/// withdrawal sweeps the whole balance to the owner, so the vault still
/// closes and the withdrawal still succeeds. The donor is the market owner,
/// whose opening deposit minted one share.
#[test]
fn donated_shares_cannot_keep_the_vault_open() {
    let test = &mut new_test();
    let w = base_world(test);
    bootstrap_position(test, &w);
    let vault = collateral_vault(test, &w);

    donate_owner_share(test, &w, vault);

    withdraw(test, &w, 1_000 * UNIT)
        .succeeds()
        .is_closed(vault)
        .has_tokens(BORROWER_COLLATERAL_SHARE, 1_000 * UNIT + 1);
}

/// Price at which the capped repayment seizes the whole deposit: at $0.3675
/// the 1,000 collateral units are worth $367.50, and the close factor caps the
/// repayment at half the $700 debt, $350, whose value plus the 5% bonus is
/// exactly $367.50.
const PRICE_TO_SEIZE_EVERYTHING: i128 = 367_500_000_000_000_000;

/// A seizure that takes every collateral share closes the collateral vault.
/// Its rent goes into the obligation account, not to any wallet, so
/// liquidation takes no account the borrower controls; the owner's wallet is
/// untouched until `close_obligation` hands it back.
#[test]
fn seizing_all_collateral_closes_the_vault_into_the_obligation() {
    let test = &mut new_test();
    let w = base_world(test);
    bootstrap_position(test, &w);
    borrow(test, &w, 700 * UNIT).succeeds();
    set_price(test, &w, COLLATERAL_MINT, PRICE_TO_SEIZE_EVERYTHING);
    let vault = collateral_vault(test, &w);
    let vault_rent = test.lamports(&vault);
    let obligation_before = test.lamports(&w.obligation);
    let owner_before = test.lamports(&BORROWER);

    liquidate(test, &w, 350 * UNIT)
        .succeeds()
        .is_closed(vault)
        .has_tokens(LIQUIDATOR_COLLATERAL_SHARE, 1_000 * UNIT)
        .has_lamports(w.obligation, obligation_before + vault_rent);
    // The owner's wallet is not even part of the liquidation.
    assert_eq!(test.lamports(&BORROWER), owner_before);
    assert_eq!(test.read::<Obligation>(&w.obligation).deposited_shares, 0);
}

/// Share tokens sent straight to the vault are not recorded in the
/// obligation. A seizure that empties the vault sweeps them to the liquidator
/// with the seized shares, so the vault can still close. The donor is the
/// market owner, whose opening deposit minted one share.
#[test]
fn seizing_all_collateral_sweeps_donated_shares_to_the_liquidator() {
    let test = &mut new_test();
    let w = base_world(test);
    bootstrap_position(test, &w);
    borrow(test, &w, 700 * UNIT).succeeds();
    let vault = collateral_vault(test, &w);
    donate_owner_share(test, &w, vault);

    set_price(test, &w, COLLATERAL_MINT, PRICE_TO_SEIZE_EVERYTHING);
    let vault_rent = test.lamports(&vault);
    let obligation_before = test.lamports(&w.obligation);
    liquidate(test, &w, 350 * UNIT)
        .succeeds()
        .is_closed(vault)
        .has_tokens(LIQUIDATOR_COLLATERAL_SHARE, 1_000 * UNIT + 1)
        .has_lamports(w.obligation, obligation_before + vault_rent);
}

/// A seizure that leaves shares behind leaves the vault open, holding exactly
/// the shares the obligation still records.
#[test]
fn partial_liquidation_keeps_the_vault_open() {
    let test = &mut new_test();
    let w = base_world(test);
    bootstrap_position(test, &w);
    borrow(test, &w, 700 * UNIT).succeeds();
    set_price(test, &w, COLLATERAL_MINT, cents(50));
    let vault = collateral_vault(test, &w);

    liquidate(test, &w, 100 * UNIT).succeeds();
    let seized = test.tokens(LIQUIDATOR_COLLATERAL_SHARE);
    assert!(seized > 0);
    let remaining = test.read::<Obligation>(&w.obligation).deposited_shares;
    assert_eq!(remaining, 1_000 * UNIT - seized);
    assert_eq!(test.tokens(vault), remaining);
}

/// The vault rent a liquidation left in the obligation returns to the owner
/// when they close it: once the remaining debt is repaid, `close_obligation`
/// pays out the obligation's own rent and the vault's together. quasar-test
/// charges no transaction fee, so the owner's balance rises by exactly both.
#[test]
fn close_obligation_after_full_liquidation_returns_both_rents_to_the_owner() {
    let test = &mut new_test();
    let w = base_world(test);
    bootstrap_position(test, &w);
    borrow(test, &w, 700 * UNIT).succeeds();
    set_price(test, &w, COLLATERAL_MINT, PRICE_TO_SEIZE_EVERYTHING);
    let vault_rent = test.lamports(&collateral_vault(test, &w));
    let obligation_rent = test.lamports(&w.obligation);
    liquidate(test, &w, 350 * UNIT).succeeds();

    // The seizure repaid $350 of the $700; the borrower repays the rest.
    repay(test, &w, 1_000 * UNIT).succeeds();
    assert_eq!(test.read::<Obligation>(&w.obligation).borrowed_principal, 0);
    assert_eq!(test.lamports(&w.obligation), obligation_rent + vault_rent);

    let owner_before = test.lamports(&BORROWER);
    close_obligation(test, &w)
        .succeeds()
        .is_closed(w.obligation)
        .has_lamports(BORROWER, owner_before + obligation_rent + vault_rent);
}

/// An owner may liquidate their own unhealthy position: they repay their own
/// debt and take their own collateral at the bonus. Pointless economically,
/// but not refused.
#[test]
fn owner_can_liquidate_their_own_obligation() {
    let test = &mut new_test();
    let w = base_world(test);
    bootstrap_position(test, &w);
    borrow(test, &w, 700 * UNIT).succeeds();
    set_price(test, &w, COLLATERAL_MINT, cents(50));
    assert_eq!(test.tokens(BORROWER_COLLATERAL_SHARE), 0);

    liquidate_as(
        test,
        &w,
        BORROWER,
        BORROWER_BORROW,
        BORROWER_COLLATERAL_SHARE,
        100 * UNIT,
    )
    .succeeds()
    .has_tokens(BORROWER_BORROW, 600 * UNIT);
    let seized = test.tokens(BORROWER_COLLATERAL_SHARE);
    assert!(seized > 0);
    assert_eq!(
        test.read::<Obligation>(&w.obligation).deposited_shares,
        1_000 * UNIT - seized
    );
}

/// An owner may also liquidate their own position down to nothing: the
/// seizure empties the vault, which closes into the obligation account, while
/// the owner signs as the liquidator. The owner gets every share back and the
/// vault's rent waits in the obligation.
#[test]
fn owner_can_liquidate_their_own_obligation_to_empty() {
    let test = &mut new_test();
    let w = base_world(test);
    bootstrap_position(test, &w);
    borrow(test, &w, 700 * UNIT).succeeds();
    set_price(test, &w, COLLATERAL_MINT, PRICE_TO_SEIZE_EVERYTHING);
    let vault = collateral_vault(test, &w);
    let vault_rent = test.lamports(&vault);
    let obligation_before = test.lamports(&w.obligation);
    assert_eq!(test.tokens(BORROWER_COLLATERAL_SHARE), 0);

    liquidate_as(
        test,
        &w,
        BORROWER,
        BORROWER_BORROW,
        BORROWER_COLLATERAL_SHARE,
        350 * UNIT,
    )
    .succeeds()
    .is_closed(vault)
    .has_tokens(BORROWER_BORROW, 350 * UNIT)
    .has_tokens(BORROWER_COLLATERAL_SHARE, 1_000 * UNIT)
    .has_lamports(w.obligation, obligation_before + vault_rent);
    assert_eq!(test.read::<Obligation>(&w.obligation).deposited_shares, 0);
}

/// A liquidation that takes all the collateral and half the debt leaves the
/// obligation holding debt and nothing else, and `close_obligation` refuses it
/// until that debt is repaid.
#[test]
fn close_obligation_refused_while_debt_remains_after_full_liquidation() {
    let test = &mut new_test();
    let w = base_world(test);
    bootstrap_position(test, &w);
    borrow(test, &w, 700 * UNIT).succeeds();
    set_price(test, &w, COLLATERAL_MINT, PRICE_TO_SEIZE_EVERYTHING);
    liquidate(test, &w, 350 * UNIT).succeeds();
    let obligation = test.read::<Obligation>(&w.obligation);
    assert_eq!(obligation.deposited_shares, 0);
    assert!(obligation.borrowed_principal > 0);

    close_obligation(test, &w).fails_with(LendingError::ObligationNotEmpty);
    assert!(test.lamports(&w.obligation) > 0);
}

/// After a liquidation closes the vault, the owner can post collateral again:
/// the deposit recreates the vault, paid for by the owner, and the old vault's
/// rent stays in the obligation. The owner has no shares left, so the
/// liquidator hands 600 back with an SPL `transfer_checked` (instruction 12).
#[test]
fn redeposit_after_full_liquidation_recreates_the_vault() {
    let test = &mut new_test();
    let w = base_world(test);
    bootstrap_position(test, &w);
    borrow(test, &w, 700 * UNIT).succeeds();
    set_price(test, &w, COLLATERAL_MINT, PRICE_TO_SEIZE_EVERYTHING);
    let vault = collateral_vault(test, &w);
    let vault_rent = test.lamports(&vault);
    let obligation_rent = test.lamports(&w.obligation);
    liquidate(test, &w, 350 * UNIT).succeeds().is_closed(vault);

    let mut data = vec![12u8];
    data.extend_from_slice(&(600 * UNIT).to_le_bytes());
    data.push(DECIMALS);
    test.send(Instruction {
        program_id: SPL_TOKEN_PROGRAM_ID,
        accounts: vec![
            AccountMeta::new(LIQUIDATOR_COLLATERAL_SHARE, false),
            AccountMeta::new_readonly(w.collateral_share_mint, false),
            AccountMeta::new(BORROWER_COLLATERAL_SHARE, false),
            AccountMeta::new_readonly(LIQUIDATOR, true),
        ],
        data,
    })
    .succeeds()
    .has_tokens(BORROWER_COLLATERAL_SHARE, 600 * UNIT);

    test.send(DepositObligationCollateralInstruction {
        owner: BORROWER,
        lending_market: w.market,
        reserve: w.collateral_reserve,
        share_mint: w.collateral_share_mint,
        owner_share: BORROWER_COLLATERAL_SHARE,
        shares: 600 * UNIT,
    })
    .succeeds()
    .has_tokens(vault, 600 * UNIT)
    .has_tokens(BORROWER_COLLATERAL_SHARE, 0)
    .has_lamports(vault, vault_rent)
    .has_lamports(w.obligation, obligation_rent + vault_rent);
    assert_eq!(
        test.read::<Obligation>(&w.obligation).deposited_shares,
        600 * UNIT
    );
}

/// With no debt the withdraw handler ignores the borrow reserve and borrow
/// price accounts, so a debt-free borrower can pass any: here a reserve the
/// obligation never borrowed from and a feed that is not that reserve's. With
/// debt, the same accounts are refused.
/// Only the market's owner may publish its prices. `LendingMarket` stores an
/// `owner` field, and `owner()` on its wrapper is the program that owns the
/// account, so this shows the check reads the stored field: the owner's call
/// succeeds and a stranger's is refused with `HasOne`.
#[test]
fn only_the_market_owner_sets_prices() {
    let test = &mut new_test();
    let w = base_world(test);
    setup_empty_markets(test, &w);

    test.send(SetPriceInstruction {
        owner: SUPPLIER,
        lending_market: w.market,
        mint: BORROW_MINT,
        price_mantissa: dollars(2),
        exponent: EXP,
        confidence: narrow_band(dollars(2)),
    })
    .fails_with(quasar_lang::error::Error::HasOne);
    assert_eq!(
        test.read::<quasar_lending::state::PriceFeed>(&w.borrow_price)
            .price_mantissa,
        dollars(1)
    );
}

#[test]
fn debt_free_withdraw_ignores_the_borrow_accounts() {
    let test = &mut new_test();
    let w = base_world(test);
    bootstrap_position(test, &w);
    // An unrelated reserve, for the quote mint.
    set_price(test, &w, QUOTE_MINT, dollars(1));
    initialize_reserve(test, &w, QUOTE_MINT);
    let quote_reserve = test.derive_pda(Reserve::seeds(&w.market, &QUOTE_MINT));

    // The closure builds the instruction and the caller sends it: a closure
    // cannot return an outcome that borrows the test it is given.
    let withdraw_with_unrelated_borrow_accounts =
        |shares: u64| WithdrawObligationCollateralInstruction {
            owner: BORROWER,
            lending_market: w.market,
            collateral_reserve: w.collateral_reserve,
            collateral_price: w.collateral_price,
            share_mint: w.collateral_share_mint,
            borrow_reserve: quote_reserve,
            borrow_price: w.borrow_price,
            owner_share: BORROWER_COLLATERAL_SHARE,
            shares,
        };

    test.send(withdraw_with_unrelated_borrow_accounts(400 * UNIT))
        .succeeds()
        .has_tokens(BORROWER_COLLATERAL_SHARE, 400 * UNIT);

    borrow(test, &w, 100 * UNIT).succeeds();
    test.send(withdraw_with_unrelated_borrow_accounts(UNIT))
        .fails_with(LendingError::WrongReserve);
}

/// The scenarios below move the slot and the Clock's timestamp independently:
/// interest accrues on `unix_timestamp`, while price freshness and the restart
/// check are counted in slots. The `World` here drives the runtime's sysvars
/// directly and builds raw instructions, through the small `quasar_svm`
/// module below, loading the compiled program at runtime.
mod clock_warp {
    use {
        super::{
            ATTACKER, ATTACKER_BORROW, ATTACKER_BORROW_SHARE, ATTACKER_COLLATERAL,
            ATTACKER_COLLATERAL_SHARE, BORROW_MINT, BORROWER, BORROWER_BORROW, BORROWER_COLLATERAL,
            BORROWER_COLLATERAL_SHARE, COLLATERAL_MINT, DECIMALS, MARKET_ID, OPENING_DEPOSIT,
            OWNER, OWNER_BORROW, OWNER_BORROW_SHARE, OWNER_COLLATERAL, OWNER_COLLATERAL_SHARE,
            QUOTE_MINT, SUPPLIER, SUPPLIER_BORROW, SUPPLIER_BORROW_SHARE, UNIT, VICTIM,
            VICTIM_BORROW, VICTIM_BORROW_SHARE,
        },
        super::{DEFAULT_MAX_CONFIDENCE_BPS, EXP, TENTH_OF_A_YEAR, dollars, narrow_band},
        quasar_lending::{
            constants::{FIXED_POINT_SCALE, MINIMUM_SHARES},
            math::{
                borrow_rate_per_second, current_debt, net_total_liquidity, total_shares,
                utilization_bps,
            },
            state::Reserve,
        },
        quasar_svm::{Account, AccountMeta, Instruction, Pubkey, QuasarSvm},
        spl_token_interface::state::{Account as SplToken, AccountState, Mint as SplMint},
    };

    /// The parts of the 0.1.0 `quasar-svm` API these scenarios use, rebuilt on
    /// `quasar-test`, so the scenarios read as they did. The sysvars are
    /// Mollusk's own: each instruction runs with them, and the Clock and
    /// LastRestartSlot accounts are stored from them first, since `Test`
    /// otherwise keeps the Clock account it started with.
    mod quasar_svm {
        pub use quasar_lang::{
            Address as Pubkey, ProgramError,
            client::{AccountMeta, Instruction},
        };
        use {
            mollusk_svm::sysvar::Sysvars,
            quasar_lang::wrapper::ProgramId,
            quasar_spl::token::Token,
            quasar_test::Test,
            solana_program_pack::Pack,
            spl_token_interface::state::{Account as SplToken, Mint as SplMint},
            std::cell::RefCell,
        };

        pub const SPL_TOKEN_PROGRAM_ID: Pubkey = Token::ID;

        pub mod system_program {
            use super::Pubkey;
            pub const ID: Pubkey = Pubkey::new_from_array([0; 32]);
        }

        pub mod solana_sdk_ids {
            pub mod sysvar {
                pub mod rent {
                    use quasar_lang::sysvar::{Rent, SysvarData};
                    pub const ID: super::super::super::Pubkey = Rent::ID;
                }
            }
        }

        pub struct Account {
            pub address: Pubkey,
            pub lamports: u64,
            pub data: Vec<u8>,
            pub owner: Pubkey,
        }

        pub mod token {
            use super::*;

            pub fn create_keyed_system_account(address: &Pubkey, lamports: u64) -> Account {
                Account {
                    address: *address,
                    lamports,
                    data: vec![],
                    owner: system_program::ID,
                }
            }

            pub fn create_keyed_mint_account(address: &Pubkey, mint: &SplMint) -> Account {
                let mut data = vec![0; SplMint::LEN];
                mint.pack_into_slice(&mut data);
                token_owned(address, data)
            }

            pub fn create_keyed_token_account(address: &Pubkey, account: &SplToken) -> Account {
                let mut data = vec![0; SplToken::LEN];
                account.pack_into_slice(&mut data);
                token_owned(address, data)
            }

            fn token_owned(address: &Pubkey, data: Vec<u8>) -> Account {
                Account {
                    address: *address,
                    // The rent-exempt balance under the runtime's default rent.
                    lamports: rent_exempt(data.len()),
                    data,
                    owner: Token::ID,
                }
            }

            fn rent_exempt(len: usize) -> u64 {
                (128 + len as u64) * 3_480 * 2
            }
        }

        pub struct QuasarSvm {
            test: Test,
            pub sysvars: Sysvars,
        }

        impl QuasarSvm {
            /// The program from `target/deploy`, and classic SPL Token.
            pub fn new() -> Self {
                let mut test = Test::new(quasar_lending::ID, "quasar_lending");
                test.add_elf(Token::ID, Test::spl_token_elf());
                let sysvars = std::mem::take(&mut test.runtime().sysvars);
                Self { test, sysvars }
            }

            pub fn set_account(&mut self, account: Account) {
                self.test.set(
                    account.address,
                    account.owner,
                    account.lamports,
                    account.data,
                );
            }

            pub fn get_account(&self, address: &Pubkey) -> Option<Account> {
                account_in(&self.test.state(), address)
            }

            pub fn process_instruction(
                &mut self,
                instruction: &Instruction,
                _accounts: &[Account],
            ) -> ExecutionResult {
                let runtime = self.test.runtime();
                std::mem::swap(&mut runtime.sysvars, &mut self.sysvars);
                for (key, account) in [
                    runtime.sysvars.keyed_account_for_clock_sysvar(),
                    runtime.sysvars.keyed_account_for_last_restart_slot_sysvar(),
                ] {
                    self.test
                        .set(key, account.owner, account.lamports, account.data);
                }
                let outcome = self.test.run(instruction.clone());
                std::mem::swap(&mut self.test.runtime().sysvars, &mut self.sysvars);
                ExecutionResult {
                    outcome: RefCell::new(Some(outcome)),
                    state: self.test.state(),
                }
            }
        }

        fn account_in(
            state: &[(Pubkey, Pubkey, u64, Vec<u8>)],
            address: &Pubkey,
        ) -> Option<Account> {
            state
                .iter()
                .find(|(key, ..)| key == address)
                .map(|(key, owner, lamports, data)| Account {
                    address: *key,
                    lamports: *lamports,
                    data: data.clone(),
                    owner: *owner,
                })
        }

        /// One instruction's result, and every account after it.
        pub struct ExecutionResult {
            outcome: RefCell<Option<quasar_test::Outcome>>,
            state: Vec<(Pubkey, Pubkey, u64, Vec<u8>)>,
        }

        impl ExecutionResult {
            fn check(&self, assert: impl FnOnce(quasar_test::Outcome) -> quasar_test::Outcome) {
                let mut outcome = self.outcome.borrow_mut();
                let checked = assert(outcome.take().expect("an outcome"));
                *outcome = Some(checked);
            }

            pub fn assert_success(&self) {
                self.check(quasar_test::Outcome::succeeds);
            }

            pub fn assert_error(&self, expected: ProgramError) {
                self.check(|outcome| outcome.fails(expected));
            }

            pub fn account(&self, address: &Pubkey) -> Option<Account> {
                account_in(&self.state, address)
            }
        }
    }

    /// The reserve's fields, as the program stores them.
    type ReserveState = Reserve;

    fn pda(seeds: &[&[u8]]) -> (Pubkey, u8) {
        Pubkey::find_program_address(seeds, &quasar_lending::ID)
    }

    fn meta(address: Pubkey, writable: bool, signer: bool) -> AccountMeta {
        if writable {
            AccountMeta::new(address, signer)
        } else {
            AccountMeta::new_readonly(address, signer)
        }
    }

    fn system(address: Pubkey) -> Account {
        quasar_svm::token::create_keyed_system_account(&address, 10_000_000_000)
    }
    fn empty(address: Pubkey) -> Account {
        Account {
            address,
            lamports: 0,
            data: vec![],
            owner: quasar_svm::system_program::ID,
        }
    }
    fn mint(address: Pubkey, authority: Pubkey) -> Account {
        quasar_svm::token::create_keyed_mint_account(
            &address,
            &SplMint {
                mint_authority: Some(authority).into(),
                supply: 1_000_000_000_000,
                decimals: DECIMALS,
                is_initialized: true,
                freeze_authority: None.into(),
            },
        )
    }
    fn token(address: Pubkey, the_mint: Pubkey, owner: Pubkey, amount: u64) -> Account {
        quasar_svm::token::create_keyed_token_account(
            &address,
            &SplToken {
                mint: the_mint,
                owner,
                amount,
                state: AccountState::Initialized,
                ..SplToken::default()
            },
        )
    }

    /// Read an SPL token account's amount from committed bytes (offset 64..72).
    fn balance(result: &quasar_svm::ExecutionResult, address: Pubkey) -> u64 {
        let account = result.account(&address).expect("account present");
        u64::from_le_bytes(account.data[64..72].try_into().unwrap())
    }

    struct World {
        svm: QuasarSvm,
        market: Pubkey,
        collateral_reserve: Pubkey,
        collateral_vault: Pubkey,
        collateral_share_mint: Pubkey,
        collateral_price: Pubkey,
        borrow_reserve: Pubkey,
        borrow_vault: Pubkey,
        borrow_share_mint: Pubkey,
        borrow_price: Pubkey,
    }

    impl World {
        fn new() -> Self {
            let svm = QuasarSvm::new();

            let (market, _) = pda(&[b"lending_market", &MARKET_ID.to_le_bytes()]);
            let (collateral_reserve, _) =
                pda(&[b"reserve", market.as_ref(), COLLATERAL_MINT.as_ref()]);
            let (borrow_reserve, _) = pda(&[b"reserve", market.as_ref(), BORROW_MINT.as_ref()]);
            let (collateral_vault, _) = pda(&[b"liquidity_vault", collateral_reserve.as_ref()]);
            let (borrow_vault, _) = pda(&[b"liquidity_vault", borrow_reserve.as_ref()]);
            let (collateral_share_mint, _) = pda(&[b"share_mint", collateral_reserve.as_ref()]);
            let (borrow_share_mint, _) = pda(&[b"share_mint", borrow_reserve.as_ref()]);
            // Feed PDAs are seeded by (market, mint).
            let (collateral_price, _) =
                pda(&[b"price_feed", market.as_ref(), COLLATERAL_MINT.as_ref()]);
            let (borrow_price, _) = pda(&[b"price_feed", market.as_ref(), BORROW_MINT.as_ref()]);
            let mut world = World {
                svm,
                market,
                collateral_reserve,
                collateral_vault,
                collateral_share_mint,
                collateral_price,
                borrow_reserve,
                borrow_vault,
                borrow_share_mint,
                borrow_price,
            };
            let (borrower_obligation, borrower_obligation_vault) = world.obligation(BORROWER);
            let (attacker_obligation, attacker_obligation_vault) = world.obligation(ATTACKER);

            for account in [
                system(OWNER),
                system(SUPPLIER),
                system(BORROWER),
                system(ATTACKER),
                system(VICTIM),
                mint(COLLATERAL_MINT, OWNER),
                mint(BORROW_MINT, OWNER),
                mint(QUOTE_MINT, OWNER),
                // PDAs created by the program.
                empty(market),
                empty(collateral_reserve),
                empty(borrow_reserve),
                empty(collateral_vault),
                empty(borrow_vault),
                empty(collateral_share_mint),
                empty(borrow_share_mint),
                empty(collateral_price),
                empty(borrow_price),
                empty(borrower_obligation),
                empty(borrower_obligation_vault),
                empty(attacker_obligation),
                empty(attacker_obligation_vault),
                // Funded user token accounts.
                token(SUPPLIER_BORROW, BORROW_MINT, SUPPLIER, 1_000 * UNIT),
                token(SUPPLIER_BORROW_SHARE, borrow_share_mint, SUPPLIER, 0),
                token(BORROWER_COLLATERAL, COLLATERAL_MINT, BORROWER, 1_000 * UNIT),
                token(
                    BORROWER_COLLATERAL_SHARE,
                    collateral_share_mint,
                    BORROWER,
                    0,
                ),
                token(BORROWER_BORROW, BORROW_MINT, BORROWER, 0),
                // The owner's opening deposits come from these; once they are
                // made, `OWNER_BORROW` is empty again and receives collected
                // program fees.
                token(OWNER_BORROW, BORROW_MINT, OWNER, OPENING_DEPOSIT),
                token(OWNER_BORROW_SHARE, borrow_share_mint, OWNER, 0),
                token(OWNER_COLLATERAL, COLLATERAL_MINT, OWNER, OPENING_DEPOSIT),
                token(OWNER_COLLATERAL_SHARE, collateral_share_mint, OWNER, 0),
                token(ATTACKER_BORROW, BORROW_MINT, ATTACKER, 4_000 * UNIT),
                token(ATTACKER_BORROW_SHARE, borrow_share_mint, ATTACKER, 0),
                token(ATTACKER_COLLATERAL, COLLATERAL_MINT, ATTACKER, 1_000 * UNIT),
                token(
                    ATTACKER_COLLATERAL_SHARE,
                    collateral_share_mint,
                    ATTACKER,
                    0,
                ),
                token(VICTIM_BORROW, BORROW_MINT, VICTIM, 1_000 * UNIT),
                token(VICTIM_BORROW_SHARE, borrow_share_mint, VICTIM, 0),
            ] {
                world.svm.set_account(account);
            }

            world
        }

        /// The obligation PDA `owner` opens in this market, and the vault it
        /// holds posted collateral shares in.
        fn obligation(&self, owner: Pubkey) -> (Pubkey, Pubkey) {
            let (obligation, _) = pda(&[b"obligation", self.market.as_ref(), owner.as_ref()]);
            let (obligation_vault, _) = pda(&[
                b"obligation_vault",
                self.collateral_reserve.as_ref(),
                obligation.as_ref(),
            ]);
            (obligation, obligation_vault)
        }

        fn current_timestamp(&self) -> i64 {
            self.svm.sysvars.clock.unix_timestamp
        }

        /// Advance the slot only, leaving the Clock's timestamp where it is.
        /// Price freshness is counted in slots, so this ages prices; interest
        /// is counted in seconds, so on its own this accrues none.
        /// Mollusk's `warp_to_slot` resets the timestamp to zero, so this
        /// puts it back.
        fn warp_slots(&mut self, slots: u64) {
            let timestamp = self.current_timestamp();
            let target = self.svm.sysvars.clock.slot + slots;
            self.svm.sysvars.warp_to_slot(target);
            self.svm.sysvars.clock.unix_timestamp = timestamp;
        }

        /// Move the Clock's timestamp by `seconds` (backwards when negative),
        /// leaving the slot where it is. Interest accrues on this clock.
        fn shift_timestamp(&mut self, seconds: i64) {
            self.svm.sysvars.clock.unix_timestamp += seconds;
        }

        /// Let `seconds` of wall-clock time pass: the timestamp moves by
        /// `seconds` and the slot by five a second, the network's 200 ms
        /// target, so prices age as they would. Interest accrues for exactly
        /// `seconds`, however many slots that turns out to be.
        fn warp_seconds(&mut self, seconds: i64) {
            self.warp_slots(seconds as u64 * 5);
            self.shift_timestamp(seconds);
        }

        /// Read a reserve's fields from its committed bytes: the
        /// discriminator, then the fields, as `quasar-test`'s `Test::read`
        /// decodes an account.
        fn reserve(&self, address: Pubkey) -> ReserveState {
            let account = self.svm.get_account(&address).expect("reserve present");
            let discriminator = <Reserve as quasar_lang::account::Kind>::DISCRIMINATOR;
            let fields = account
                .data
                .strip_prefix(discriminator)
                .expect("a reserve's discriminator");
            quasar_lang::zeropod::from_slice::<Reserve>(fields).expect("a reserve")
        }

        /// Read an SPL token account's amount from the committed state, as
        /// `balance` reads it from one instruction's result.
        fn tokens(&self, address: Pubkey) -> u64 {
            let account = self.svm.get_account(&address).expect("account present");
            u64::from_le_bytes(account.data[64..72].try_into().unwrap())
        }

        /// The borrow reserve's liquidity, net of program fees, and the share
        /// count every conversion divides by, as the program prices them.
        fn borrow_reserve_totals(&self) -> (u128, u128) {
            let reserve = self.reserve(self.borrow_reserve);
            let total = net_total_liquidity(
                reserve.available_liquidity,
                reserve.borrowed_principal,
                reserve.borrow_accumulation_factor,
                reserve.accumulated_program_fees,
            )
            .unwrap();
            let shares = total_shares(reserve.share_mint_supply).unwrap();
            (total, shares)
        }

        fn run(&mut self, data: Vec<u8>, metas: Vec<AccountMeta>) -> quasar_svm::ExecutionResult {
            let instruction = Instruction {
                program_id: quasar_lending::ID,
                accounts: metas,
                data,
            };
            self.svm.process_instruction(&instruction, &[])
        }

        fn init_market(&mut self) {
            // Instruction data: [discriminator 0][market_id u64 LE].
            let mut data = vec![0u8];
            data.extend_from_slice(&MARKET_ID.to_le_bytes());
            let metas = vec![
                meta(OWNER, true, true),
                meta(self.market, true, false),
                meta(QUOTE_MINT, false, false),
                meta(quasar_svm::system_program::ID, false, false),
            ];
            self.run(data, metas).assert_success();
        }

        /// Publish a price with a narrow confidence band, one the reserve
        /// config accepts.
        fn set_price(&mut self, the_mint: Pubkey, price_feed: Pubkey, mantissa: i128) {
            let mut data = vec![2u8];
            data.extend_from_slice(&mantissa.to_le_bytes());
            data.extend_from_slice(&EXP.to_le_bytes());
            data.extend_from_slice(&narrow_band(mantissa).to_le_bytes());
            let metas = vec![
                meta(OWNER, true, true),
                meta(self.market, false, false),
                meta(price_feed, true, false),
                meta(the_mint, false, false),
                meta(quasar_svm::system_program::ID, false, false),
            ];
            self.run(data, metas).assert_success();
        }

        fn initialize_reserve(
            &mut self,
            the_mint: Pubkey,
            reserve: Pubkey,
            vault: Pubkey,
            share: Pubkey,
            price: Pubkey,
            reserve_factor_bps: u16,
        ) {
            // 75% LTV, 80% liquidation threshold, 5% bonus, 50% close factor,
            // the given reserve factor, kink 80%, 2% / 20% / 150% APR curve,
            // and a 1% confidence limit on the price feed.
            let config: [u16; 10] = [
                7_500,
                8_000,
                500,
                5_000,
                reserve_factor_bps,
                8_000,
                200,
                2_000,
                15_000,
                DEFAULT_MAX_CONFIDENCE_BPS,
            ];
            let mut data = vec![1u8];
            for value in config {
                data.extend_from_slice(&value.to_le_bytes());
            }
            let metas = vec![
                meta(OWNER, true, true),
                meta(self.market, false, false),
                meta(reserve, true, false),
                meta(the_mint, false, false),
                meta(vault, true, false),
                meta(share, true, false),
                meta(price, false, false),
                meta(quasar_svm::SPL_TOKEN_PROGRAM_ID, false, false),
                meta(quasar_svm::system_program::ID, false, false),
            ];
            self.run(data, metas).assert_success();
        }

        /// Create the market and both reserves, then open each reserve with the
        /// owner's deposit, as the quasar-test harness does.
        fn setup_markets(&mut self) {
            self.setup_empty_markets();
            self.open_collateral_reserve();
            self.open_borrow_reserve();
        }

        /// Create the market and both reserves with no deposits, for tests of
        /// the first deposit itself. Both reserves keep a 10% reserve factor.
        fn setup_empty_markets(&mut self) {
            self.setup_empty_markets_with_borrow_reserve_factor(1_000);
        }

        /// As `setup_empty_markets`, with the borrow reserve keeping
        /// `borrow_reserve_factor_bps` of interest as fees.
        fn setup_empty_markets_with_borrow_reserve_factor(
            &mut self,
            borrow_reserve_factor_bps: u16,
        ) {
            self.init_market();
            self.set_price(COLLATERAL_MINT, self.collateral_price, dollars(1));
            self.set_price(BORROW_MINT, self.borrow_price, dollars(1));
            self.initialize_reserve(
                COLLATERAL_MINT,
                self.collateral_reserve,
                self.collateral_vault,
                self.collateral_share_mint,
                self.collateral_price,
                1_000,
            );
            self.initialize_reserve(
                BORROW_MINT,
                self.borrow_reserve,
                self.borrow_vault,
                self.borrow_share_mint,
                self.borrow_price,
                borrow_reserve_factor_bps,
            );
        }

        fn open_collateral_reserve(&mut self) {
            self.deposit(
                OWNER,
                self.collateral_reserve,
                COLLATERAL_MINT,
                self.collateral_vault,
                self.collateral_share_mint,
                OWNER_COLLATERAL,
                OWNER_COLLATERAL_SHARE,
                OPENING_DEPOSIT,
            )
            .assert_success();
        }

        fn open_borrow_reserve(&mut self) {
            self.supply(OWNER, OWNER_BORROW, OWNER_BORROW_SHARE, OPENING_DEPOSIT)
                .assert_success();
        }

        #[allow(clippy::too_many_arguments)]
        fn deposit(
            &mut self,
            supplier: Pubkey,
            reserve: Pubkey,
            the_mint: Pubkey,
            vault: Pubkey,
            share: Pubkey,
            supplier_liq: Pubkey,
            supplier_share: Pubkey,
            amount: u64,
        ) -> quasar_svm::ExecutionResult {
            let mut data = vec![3u8];
            data.extend_from_slice(&amount.to_le_bytes());
            let metas = vec![
                meta(supplier, true, true),
                meta(reserve, true, false),
                meta(the_mint, false, false),
                meta(vault, true, false),
                meta(share, true, false),
                meta(supplier_liq, true, false),
                meta(supplier_share, true, false),
                meta(quasar_svm::SPL_TOKEN_PROGRAM_ID, false, false),
            ];
            self.run(data, metas)
        }

        /// Deposit into the borrow reserve.
        fn supply(
            &mut self,
            supplier: Pubkey,
            supplier_liq: Pubkey,
            supplier_share: Pubkey,
            amount: u64,
        ) -> quasar_svm::ExecutionResult {
            self.deposit(
                supplier,
                self.borrow_reserve,
                BORROW_MINT,
                self.borrow_vault,
                self.borrow_share_mint,
                supplier_liq,
                supplier_share,
                amount,
            )
        }

        fn redeem(
            &mut self,
            supplier: Pubkey,
            supplier_liq: Pubkey,
            supplier_share: Pubkey,
            shares: u64,
        ) -> quasar_svm::ExecutionResult {
            let mut data = vec![4u8];
            data.extend_from_slice(&shares.to_le_bytes());
            let metas = vec![
                meta(supplier, true, true),
                meta(self.borrow_reserve, true, false),
                meta(BORROW_MINT, false, false),
                meta(self.borrow_vault, true, false),
                meta(self.borrow_share_mint, true, false),
                meta(supplier_liq, true, false),
                meta(supplier_share, true, false),
                meta(quasar_svm::SPL_TOKEN_PROGRAM_ID, false, false),
            ];
            self.run(data, metas)
        }

        fn initialize_obligation(&mut self, owner: Pubkey) {
            let (obligation, _) = self.obligation(owner);
            let metas = vec![
                meta(owner, true, true),
                meta(self.market, false, false),
                meta(obligation, true, false),
                meta(quasar_svm::system_program::ID, false, false),
            ];
            self.run(vec![5], metas).assert_success();
        }

        fn post_collateral(
            &mut self,
            owner: Pubkey,
            owner_share: Pubkey,
            shares: u64,
        ) -> quasar_svm::ExecutionResult {
            let (obligation, obligation_vault) = self.obligation(owner);
            let mut data = vec![6u8];
            data.extend_from_slice(&shares.to_le_bytes());
            let metas = vec![
                meta(owner, true, true),
                meta(self.market, false, false),
                meta(obligation, true, false),
                meta(self.collateral_reserve, false, false),
                meta(self.collateral_share_mint, false, false),
                meta(obligation_vault, true, false),
                meta(owner_share, true, false),
                meta(quasar_svm::solana_sdk_ids::sysvar::rent::ID, false, false),
                meta(quasar_svm::SPL_TOKEN_PROGRAM_ID, false, false),
                meta(quasar_svm::system_program::ID, false, false),
            ];
            self.run(data, metas)
        }

        fn borrow(
            &mut self,
            owner: Pubkey,
            owner_liquidity: Pubkey,
            amount: u64,
        ) -> quasar_svm::ExecutionResult {
            let (obligation, _) = self.obligation(owner);
            let mut data = vec![8u8];
            data.extend_from_slice(&amount.to_le_bytes());
            let metas = vec![
                meta(owner, true, true),
                meta(self.market, false, false),
                meta(obligation, true, false),
                meta(self.collateral_reserve, true, false),
                meta(self.collateral_price, false, false),
                meta(self.borrow_reserve, true, false),
                meta(self.borrow_price, false, false),
                meta(BORROW_MINT, false, false),
                meta(self.borrow_vault, true, false),
                meta(owner_liquidity, true, false),
                meta(quasar_svm::SPL_TOKEN_PROGRAM_ID, false, false),
            ];
            self.run(data, metas)
        }

        /// `repayer` pays down the debt on `owner`'s obligation. The handler
        /// caps the repayment at what is owed.
        fn repay(
            &mut self,
            repayer: Pubkey,
            repayer_liquidity: Pubkey,
            owner: Pubkey,
            amount: u64,
        ) -> quasar_svm::ExecutionResult {
            let (obligation, _) = self.obligation(owner);
            let mut data = vec![9u8];
            data.extend_from_slice(&amount.to_le_bytes());
            let metas = vec![
                meta(repayer, true, true),
                meta(obligation, true, false),
                meta(self.borrow_reserve, true, false),
                meta(BORROW_MINT, false, false),
                meta(self.borrow_vault, true, false),
                meta(repayer_liquidity, true, false),
                meta(quasar_svm::SPL_TOKEN_PROGRAM_ID, false, false),
            ];
            self.run(data, metas)
        }

        /// `owner` withdraws `shares` of posted collateral to `owner_share`.
        /// The borrow reserve and its feed are passed either way; the
        /// handler reads them only when the obligation has debt.
        fn withdraw(
            &mut self,
            owner: Pubkey,
            owner_share: Pubkey,
            shares: u64,
        ) -> quasar_svm::ExecutionResult {
            let (obligation, obligation_vault) = self.obligation(owner);
            let mut data = vec![7u8];
            data.extend_from_slice(&shares.to_le_bytes());
            let metas = vec![
                meta(owner, true, true),
                meta(self.market, false, false),
                meta(obligation, true, false),
                meta(self.collateral_reserve, true, false),
                meta(self.collateral_price, false, false),
                meta(self.collateral_share_mint, false, false),
                meta(self.borrow_reserve, false, false),
                meta(self.borrow_price, false, false),
                meta(obligation_vault, true, false),
                meta(owner_share, true, false),
                meta(quasar_svm::SPL_TOKEN_PROGRAM_ID, false, false),
            ];
            self.run(data, metas)
        }

        /// `signer` tries to close `owner`'s obligation, taking its rent.
        fn close_obligation(
            &mut self,
            signer: Pubkey,
            owner: Pubkey,
        ) -> quasar_svm::ExecutionResult {
            let (obligation, _) = self.obligation(owner);
            let metas = vec![
                meta(signer, true, true),
                meta(self.market, false, false),
                meta(obligation, true, false),
            ];
            self.run(vec![12u8], metas)
        }

        /// Supplier funds the borrow reserve; borrower posts 1000 units of collateral.
        fn bootstrap_position(&mut self) {
            self.setup_markets();
            self.supply(
                SUPPLIER,
                SUPPLIER_BORROW,
                SUPPLIER_BORROW_SHARE,
                1_000 * UNIT,
            )
            .assert_success();
            self.deposit(
                BORROWER,
                self.collateral_reserve,
                COLLATERAL_MINT,
                self.collateral_vault,
                self.collateral_share_mint,
                BORROWER_COLLATERAL,
                BORROWER_COLLATERAL_SHARE,
                1_000 * UNIT,
            )
            .assert_success();
            self.initialize_obligation(BORROWER);
            self.post_collateral(BORROWER, BORROWER_COLLATERAL_SHARE, 1_000 * UNIT)
                .assert_success();
        }

        /// Accrue the borrow reserve. This port has no `refresh_reserve`: every
        /// handler that reads a reserve accrues it first. Redeeming one share
        /// is the smallest such call that needs no price, so it stands in for
        /// the refresh here.
        fn refresh_borrow_reserve(&mut self) {
            self.redeem(SUPPLIER, SUPPLIER_BORROW, SUPPLIER_BORROW_SHARE, 1)
                .assert_success();
        }

        /// Market owner collects accrued program fees from the borrow reserve
        /// into `OWNER_BORROW`. The handler accrues interest itself, so no
        /// separate refresh.
        fn collect_borrow_fees(&mut self) -> quasar_svm::ExecutionResult {
            let metas = vec![
                meta(OWNER, true, true),
                meta(self.market, false, false),
                meta(self.borrow_reserve, true, false),
                meta(BORROW_MINT, false, false),
                meta(self.borrow_vault, true, false),
                meta(OWNER_BORROW, true, false),
                meta(quasar_svm::SPL_TOKEN_PROGRAM_ID, false, false),
            ];
            self.run(vec![11u8], metas)
        }
    }

    #[test]
    fn interest_accrues_and_lifts_share_value() {
        let mut world = World::new();
        world.bootstrap_position();
        world
            .borrow(BORROWER, BORROWER_BORROW, 500 * UNIT)
            .assert_success();

        // A tenth of a year passes; re-publish prices so feeds stay fresh.
        world.warp_seconds(TENTH_OF_A_YEAR);
        world.set_price(COLLATERAL_MINT, world.collateral_price, dollars(1));
        world.set_price(BORROW_MINT, world.borrow_price, dollars(1));

        // Supplier redeems 100 shares; interest on the 500 borrowed means each
        // share is now worth more than one liquidity unit.
        let result = world.redeem(SUPPLIER, SUPPLIER_BORROW, SUPPLIER_BORROW_SHARE, 100 * UNIT);
        result.assert_success();
        assert!(
            balance(&result, SUPPLIER_BORROW) > 100 * UNIT,
            "100 shares should redeem for more than 100 units after interest, got {}",
            balance(&result, SUPPLIER_BORROW)
        );
    }

    /// A cluster restart passes hours of wall-clock time in zero slots, so a
    /// price published before the halt can still look fresh by slot count.
    /// `price_scaled` must reject it until the publisher posts again.
    #[test]
    fn borrow_with_price_from_before_a_restart_is_rejected() {
        let mut world = World::new();
        world.bootstrap_position();

        // Prices were published at the current slot. Simulate a halt: the
        // cluster restarts a few slots later, well inside the staleness
        // window, so only the restart check can catch the pre-halt price.
        let restart_slot = world.svm.sysvars.clock.slot + 3;
        world.svm.sysvars.warp_to_slot(restart_slot + 2);
        world.svm.sysvars.last_restart_slot.last_restart_slot = restart_slot;

        world
            .borrow(BORROWER, BORROWER_BORROW, 100 * UNIT)
            .assert_error(quasar_lending::error::LendingError::PricePredatesRestart.into());

        // Publishing after the restart reopens the market.
        world.set_price(COLLATERAL_MINT, world.collateral_price, dollars(1));
        world.set_price(BORROW_MINT, world.borrow_price, dollars(1));
        world
            .borrow(BORROWER, BORROWER_BORROW, 100 * UNIT)
            .assert_success();
    }

    /// A borrower who owes nothing must never be locked in by the oracle. With
    /// no debt the collateral backs nothing, so the withdraw handler reads no
    /// price, and the whole deposit comes out while the feed is stale. The
    /// borrow handler is tried first to show the feed really is stale.
    #[test]
    fn debt_free_withdraw_needs_no_price() {
        let mut world = World::new();
        world.bootstrap_position();
        let (_, obligation_vault) = world.obligation(BORROWER);
        assert_eq!(world.tokens(BORROWER_COLLATERAL_SHARE), 0);
        assert_eq!(world.tokens(obligation_vault), 1_000 * UNIT);

        // Advance well past the staleness window without re-publishing prices.
        world.warp_slots(50);
        world
            .borrow(BORROWER, BORROWER_BORROW, UNIT)
            .assert_error(quasar_lending::error::LendingError::StalePrice.into());

        world
            .withdraw(BORROWER, BORROWER_COLLATERAL_SHARE, 1_000 * UNIT)
            .assert_success();
        assert_eq!(world.tokens(BORROWER_COLLATERAL_SHARE), 1_000 * UNIT);
        // The last share out closes the vault.
        assert!(
            world
                .svm
                .get_account(&obligation_vault)
                .is_none_or(|account| account.lamports == 0 && account.data.is_empty())
        );
    }

    /// Repaying the last unit zeroes the principal, so a borrower who has
    /// fully repaid is debt-free and withdraws without a price, like one who
    /// never borrowed.
    #[test]
    fn withdraw_after_full_repay_needs_no_price() {
        let mut world = World::new();
        world.bootstrap_position();
        world
            .borrow(BORROWER, BORROWER_BORROW, 500 * UNIT)
            .assert_success();
        world
            .repay(BORROWER, BORROWER_BORROW, BORROWER, 500 * UNIT)
            .assert_success();

        world.warp_slots(50);
        world
            .withdraw(BORROWER, BORROWER_COLLATERAL_SHARE, 1_000 * UNIT)
            .assert_success();
        assert_eq!(world.tokens(BORROWER_COLLATERAL_SHARE), 1_000 * UNIT);
    }

    /// With debt outstanding every check stays: a stale price refuses the
    /// withdrawal, and nothing moves.
    #[test]
    fn withdraw_with_debt_is_refused_while_the_price_is_stale() {
        let mut world = World::new();
        world.bootstrap_position();
        world
            .borrow(BORROWER, BORROWER_BORROW, 100 * UNIT)
            .assert_success();
        let (_, obligation_vault) = world.obligation(BORROWER);

        world.warp_slots(50);
        world
            .withdraw(BORROWER, BORROWER_COLLATERAL_SHARE, 1)
            .assert_error(quasar_lending::error::LendingError::StalePrice.into());
        assert_eq!(world.tokens(obligation_vault), 1_000 * UNIT);
        assert_eq!(world.tokens(BORROWER_COLLATERAL_SHARE), 0);
    }

    /// Only the owner may close their obligation and take its rent. The
    /// obligation's address is derived from the signer, so a stranger's
    /// signature derives a different address than the obligation passed and
    /// the framework refuses before the handler runs.
    #[test]
    fn non_owner_cannot_close_obligation() {
        let mut world = World::new();
        world.bootstrap_position();
        world
            .withdraw(BORROWER, BORROWER_COLLATERAL_SHARE, 1_000 * UNIT)
            .assert_success();
        let (obligation, _) = world.obligation(BORROWER);
        let rent = world.svm.get_account(&obligation).expect("open").lamports;

        world
            .close_obligation(SUPPLIER, BORROWER)
            .assert_error(quasar_svm::ProgramError::InvalidSeeds);
        assert_eq!(
            world
                .svm
                .get_account(&obligation)
                .expect("still open")
                .lamports,
            rent
        );
    }

    /// The factor after one accrual `seconds` after the last: one multiply by
    /// `1 + rate_per_second * seconds`, rounded up, exactly as the program does it.
    fn factor_after(reserve: &ReserveState, seconds: u128) -> u128 {
        let factor = reserve.borrow_accumulation_factor;
        let utilization = utilization_bps(
            reserve.available_liquidity,
            reserve.borrowed_principal,
            factor,
        )
        .unwrap();
        let rate = borrow_rate_per_second(
            utilization,
            reserve.optimal_utilization_bps,
            reserve.min_borrow_rate_bps,
            reserve.optimal_borrow_rate_bps,
            reserve.max_borrow_rate_bps,
        )
        .unwrap();
        (factor * (FIXED_POINT_SCALE + rate * seconds)).div_ceil(FIXED_POINT_SCALE)
    }

    /// What one accrual does to a reserve, worked out from its stored fields
    /// with every division rounded one way: `ceil` when `round_up`, `floor`
    /// otherwise. Returns the utilization, the APR, the per-second rate and the
    /// new factor, so a test can compare the program's factor with both
    /// roundings without calling the program's own rate functions.
    fn accrue_by_hand(
        reserve: &ReserveState,
        seconds: u128,
        round_up: bool,
    ) -> (u128, u128, u128, u128) {
        use quasar_lending::constants::{BPS_DENOMINATOR, SECONDS_PER_YEAR};
        let divide = |numerator: u128, denominator: u128| {
            if round_up {
                numerator.div_ceil(denominator)
            } else {
                numerator / denominator
            }
        };
        let factor = reserve.borrow_accumulation_factor;
        let min_rate = u128::from(reserve.min_borrow_rate_bps);
        let optimal_rate = u128::from(reserve.optimal_borrow_rate_bps);
        let max_rate = u128::from(reserve.max_borrow_rate_bps);
        let optimal_utilization = u128::from(reserve.optimal_utilization_bps);
        // The debt itself is always ceiled; that rounding is not under test here.
        let debt = (reserve.borrowed_principal * factor).div_ceil(FIXED_POINT_SCALE);
        let gross = u128::from(reserve.available_liquidity) + debt;
        let utilization = divide(debt * BPS_DENOMINATOR, gross);
        let apr_bps = if utilization <= optimal_utilization {
            min_rate + divide((optimal_rate - min_rate) * utilization, optimal_utilization)
        } else {
            optimal_rate
                + divide(
                    (max_rate - optimal_rate) * (utilization - optimal_utilization),
                    BPS_DENOMINATOR - optimal_utilization,
                )
        };
        let rate_per_second = divide(
            apr_bps * FIXED_POINT_SCALE,
            BPS_DENOMINATOR * SECONDS_PER_YEAR,
        );
        let new_factor = divide(
            factor * (FIXED_POINT_SCALE + rate_per_second * seconds),
            FIXED_POINT_SCALE,
        );
        (utilization, apr_bps, rate_per_second, new_factor)
    }

    /// Every debt is principal times the accumulation factor, so every
    /// division that leads to the factor rounds against the borrower: the
    /// utilization, the APR read off the curve, the per-second rate, and the
    /// factor's own growth all round up. The second accrual here starts from a
    /// factor that is no longer 1.0, so each of the four divisions has a
    /// remainder and flooring would give a smaller factor; the program's factor
    /// is the ceiled one.
    #[test]
    fn accumulation_factor_rounds_up_against_the_borrower() {
        let mut world = World::new();
        world.bootstrap_position();
        world
            .borrow(BORROWER, BORROWER_BORROW, 500 * UNIT)
            .assert_success();

        // The first accrual moves the factor off exactly 1.0.
        world.warp_seconds(TENTH_OF_A_YEAR);
        world.refresh_borrow_reserve();
        let before = world.reserve(world.borrow_reserve);
        let factor_before = before.borrow_accumulation_factor;
        assert!(factor_before > FIXED_POINT_SCALE);

        let seconds: u128 = 86_400;
        world.warp_seconds(seconds as i64);
        world.refresh_borrow_reserve();
        let factor = world
            .reserve(world.borrow_reserve)
            .borrow_accumulation_factor;

        let (utilization_up, apr_up, rate_up, factor_up) = accrue_by_hand(&before, seconds, true);
        let (utilization_down, apr_down, rate_down, factor_down) =
            accrue_by_hand(&before, seconds, false);
        // Every division in the chain has a remainder, so flooring each one
        // would have charged less.
        assert_eq!(utilization_up, utilization_down + 1);
        assert_eq!(apr_up, apr_down + 1);
        assert!(rate_up > rate_down);
        assert!(factor_up > factor_down);
        // The factor's own growth has a remainder too: flooring only that last
        // step, with the ceiled rate, would give one unit less.
        let growth_up = FIXED_POINT_SCALE + rate_up * seconds;
        assert_ne!((factor_before * growth_up) % FIXED_POINT_SCALE, 0);
        assert_eq!(factor_up, factor_before * growth_up / FIXED_POINT_SCALE + 1);

        assert_eq!(factor, factor_up, "the program's factor is the ceiled one");
    }

    /// The rate fields are annual, and a year is a length of wall-clock time, so
    /// interest accrues for the seconds on the Clock's timestamp and ignores the
    /// slot count. Slots passing on their own accrue nothing; seconds passing on
    /// their own accrue exactly the per-second rate times the seconds. A shorter
    /// or longer slot therefore cannot change what a borrower pays.
    #[test]
    fn interest_accrues_by_seconds_not_slots() {
        let mut world = World::new();
        world.bootstrap_position();
        world
            .borrow(BORROWER, BORROWER_BORROW, 500 * UNIT)
            .assert_success();
        let before = world.reserve(world.borrow_reserve);

        world.warp_slots(1_000_000);
        world.refresh_borrow_reserve();
        let idle = world.reserve(world.borrow_reserve);
        assert_eq!(
            idle.borrow_accumulation_factor, before.borrow_accumulation_factor,
            "a million slots with the clock standing still must accrue nothing"
        );

        let seconds = TENTH_OF_A_YEAR;
        world.shift_timestamp(seconds);
        world.refresh_borrow_reserve();
        let after = world.reserve(world.borrow_reserve);
        assert!(after.borrow_accumulation_factor > before.borrow_accumulation_factor);
        assert_eq!(
            after.borrow_accumulation_factor,
            factor_after(&idle, seconds as u128)
        );
        assert_eq!(after.last_accrual_timestamp, world.current_timestamp());
    }

    /// The leader writes the timestamp, and a timestamp at or before the stored
    /// one accrues nothing and leaves the stored stamp alone. When the clock
    /// moves forward again, only the seconds past the stored stamp are charged,
    /// so no second is charged twice.
    #[test]
    fn a_timestamp_behind_the_last_accrual_charges_nothing() {
        let mut world = World::new();
        world.bootstrap_position();
        world
            .borrow(BORROWER, BORROWER_BORROW, 500 * UNIT)
            .assert_success();
        let before = world.reserve(world.borrow_reserve);

        world.shift_timestamp(-600);
        world.refresh_borrow_reserve();
        let behind = world.reserve(world.borrow_reserve);
        assert_eq!(
            behind.borrow_accumulation_factor,
            before.borrow_accumulation_factor
        );
        assert_eq!(behind.last_accrual_timestamp, before.last_accrual_timestamp);

        // 1,600 seconds forward from the shifted clock is 1,000 past the stamp.
        world.shift_timestamp(1_600);
        world.refresh_borrow_reserve();
        assert_eq!(
            world
                .reserve(world.borrow_reserve)
                .borrow_accumulation_factor,
            factor_after(&behind, 1_000)
        );
    }

    #[test]
    fn program_fees_accrue_and_owner_can_collect() {
        let mut world = World::new();
        world.bootstrap_position();
        world
            .borrow(BORROWER, BORROWER_BORROW, 500 * UNIT)
            .assert_success();

        // A tenth of a year passes; interest accrues, and the reserve factor
        // (10%) sets some of it aside for the market owner.
        world.warp_seconds(TENTH_OF_A_YEAR);

        let result = world.collect_borrow_fees();
        result.assert_success();
        assert!(
            balance(&result, OWNER_BORROW) > 0,
            "owner should collect a positive program fee, got {}",
            balance(&result, OWNER_BORROW)
        );
    }

    /// The program fee is the program's cut of the interest, so it rounds
    /// against the user: up. One second of interest on a 500-unit borrow at
    /// the harness's curve is 3 units, a tenth of which is not whole; the fee
    /// is 1, not 0, and the suppliers' pool grows by the other 2, so fee and
    /// remainder sum to the interest and never exceed it. `collect_program_fees`
    /// accrues the reserve itself and pays the fee out, so it is the accrual
    /// here and the owner's balance is the fee.
    #[test]
    fn program_fee_rounds_up_and_suppliers_take_the_remainder() {
        let mut world = World::new();
        world.bootstrap_position();
        world
            .borrow(BORROWER, BORROWER_BORROW, 500 * UNIT)
            .assert_success();
        let before = world.reserve(world.borrow_reserve);
        let debt_before =
            current_debt(before.borrowed_principal, before.borrow_accumulation_factor).unwrap();
        let (suppliers_before, _) = world.borrow_reserve_totals();

        world.warp_seconds(1);
        let result = world.collect_borrow_fees();
        result.assert_success();

        let after = world.reserve(world.borrow_reserve);
        let interest = current_debt(after.borrowed_principal, after.borrow_accumulation_factor)
            .unwrap()
            - debt_before;
        assert_eq!(interest, 3, "one second of interest on the 500-unit borrow");
        let fee = balance(&result, OWNER_BORROW);
        assert_eq!(fee, 1, "a tenth of 3 units rounds up to 1 for the program");
        assert_eq!(after.accumulated_program_fees, 0);
        let (suppliers_after, _) = world.borrow_reserve_totals();
        assert_eq!(
            suppliers_after,
            suppliers_before + u128::from(interest - fee),
            "the suppliers' pool grows by the interest less the fee"
        );
    }

    /// First-depositor share inflation without a donation. Shares are priced
    /// against tracked total liquidity, not the vault balance, so tokens sent
    /// straight to the vault move nothing. But total liquidity also counts
    /// interest owed on borrows, and a supplier can borrow from their own
    /// reserve.
    ///
    /// The attacker opens the reserve holding a single share, borrows one minor
    /// unit of it against collateral in another reserve, and lets one second
    /// pass. Debt is rounded up, so the one unit now reads as two and the lone
    /// share is worth two units without having minted anything. From there,
    /// deposits and redemptions that round down in the pool's favor ratchet
    /// the price up: each deposit is the largest that still mints one share,
    /// and redeeming that share leaves the rounding behind for the only other
    /// share, the attacker's own. A deposit that would mint zero shares is
    /// refused (`DepositTooSmall`), so the victim is not robbed outright;
    /// instead a deposit just under two shares' worth mints one, and the
    /// attacker's share redeems half the pool.
    ///
    /// The rate curve is the harness's usual one, with the borrow reserve's
    /// reserve factor at zero. A nonzero reserve factor rounds its fee up, so
    /// the program would take the one unit of interest as its fee and the share
    /// price would not move; zero is the attacker's best case. The test asserts
    /// that the share price rises after the borrow and again after the round
    /// trips, so the attack does run. Nothing about the attack needs the market
    /// owner's cooperation or bad debt: the attacker repays what they owe.
    ///
    /// `MINIMUM_SHARES` counts as shares nobody holds in every share
    /// conversion, so the attacker's one share is 1 of 1_001 and whatever the
    /// rounding leaves behind is spread mostly across shares they cannot
    /// redeem.
    #[test]
    fn inflating_shares_through_own_borrow_does_not_pay() {
        let mut world = World::new();
        world.setup_empty_markets_with_borrow_reserve_factor(0);
        world.open_collateral_reserve();
        let budget = world.tokens(ATTACKER_BORROW);

        // Open the reserve with two shares. This port has no `refresh_reserve`,
        // so the second share is spent below as the refresh, leaving the
        // attacker holding exactly one.
        world
            .supply(
                ATTACKER,
                ATTACKER_BORROW,
                ATTACKER_BORROW_SHARE,
                MINIMUM_SHARES + 2,
            )
            .assert_success();
        assert_eq!(world.tokens(ATTACKER_BORROW_SHARE), 2);

        // Borrow one minor unit against collateral in another reserve, and let a
        // second of interest round that debt up to two.
        world
            .deposit(
                ATTACKER,
                world.collateral_reserve,
                COLLATERAL_MINT,
                world.collateral_vault,
                world.collateral_share_mint,
                ATTACKER_COLLATERAL,
                ATTACKER_COLLATERAL_SHARE,
                1_000 * UNIT,
            )
            .assert_success();
        world.initialize_obligation(ATTACKER);
        let collateral_shares = world.tokens(ATTACKER_COLLATERAL_SHARE);
        world
            .post_collateral(ATTACKER, ATTACKER_COLLATERAL_SHARE, collateral_shares)
            .assert_success();
        world.borrow(ATTACKER, ATTACKER_BORROW, 1).assert_success();
        world.warp_seconds(1);
        world
            .redeem(ATTACKER, ATTACKER_BORROW, ATTACKER_BORROW_SHARE, 1)
            .assert_success();
        assert_eq!(world.tokens(ATTACKER_BORROW_SHARE), 1);
        let reserve = world.reserve(world.borrow_reserve);
        let debt = current_debt(
            reserve.borrowed_principal,
            reserve.borrow_accumulation_factor,
        )
        .unwrap();
        assert_eq!(debt, 2);
        // The extra unit of interest went to suppliers, so a share is now worth
        // more than one minor unit.
        let (after_borrow, shares) = world.borrow_reserve_totals();
        assert!(after_borrow > shares);

        // Ratchet until one share is worth more than half the victim's deposit.
        let victim_deposit = world.tokens(VICTIM_BORROW);
        for _ in 0..64 {
            let (total, shares) = world.borrow_reserve_totals();
            if total * 2 > victim_deposit as u128 * shares {
                break;
            }
            // The largest deposit that mints exactly one share.
            let deposit = (2 * total).div_ceil(shares) - 1;
            world
                .supply(
                    ATTACKER,
                    ATTACKER_BORROW,
                    ATTACKER_BORROW_SHARE,
                    deposit as u64,
                )
                .assert_success();
            world
                .redeem(ATTACKER, ATTACKER_BORROW, ATTACKER_BORROW_SHARE, 1)
                .assert_success();
        }
        // The round trips raised the share price further.
        assert!(world.borrow_reserve_totals().0 > after_borrow);

        world
            .supply(VICTIM, VICTIM_BORROW, VICTIM_BORROW_SHARE, victim_deposit)
            .assert_success();

        // The attacker exits: redeems their share and repays the debt.
        let attacker_shares = world.tokens(ATTACKER_BORROW_SHARE);
        world
            .redeem(
                ATTACKER,
                ATTACKER_BORROW,
                ATTACKER_BORROW_SHARE,
                attacker_shares,
            )
            .assert_success();
        world
            .repay(ATTACKER, ATTACKER_BORROW, ATTACKER, 10)
            .assert_success();
        assert_eq!(world.reserve(world.borrow_reserve).borrowed_principal, 0);
        let attacker_end = world.tokens(ATTACKER_BORROW);
        assert!(
            attacker_end <= budget,
            "attacker started with {budget} and ended with {attacker_end}"
        );

        // The victim exits with everything and gets back all but a sliver.
        let victim_shares = world.tokens(VICTIM_BORROW_SHARE);
        world
            .redeem(VICTIM, VICTIM_BORROW, VICTIM_BORROW_SHARE, victim_shares)
            .assert_success();
        let victim_back = world.tokens(VICTIM_BORROW);
        assert!(
            victim_back * 1_000 >= victim_deposit * 999,
            "victim deposited {victim_deposit} and got back {victim_back}"
        );
    }
}

/// The 0.1.0 harness's fixtures and instruction builders, rebuilt on Quasar
/// 0.2.0's `quasar-test`, so the scenarios below read as they did. Quasar
/// 0.2.0's generated client takes every account in field order (it no longer
/// derives PDAs), so each builder derives the market's PDAs itself.
mod harness {
    use {
        quasar_lang::{
            Address, ProgramError,
            client::Instruction,
            pda::Seeds,
            sysvar::{Clock, Rent, SysvarData},
            wrapper::ProgramId,
        },
        quasar_lending::{
            AmountArgs, ID, InitializeLendingMarketArgs, InitializeReserveArgs, SetPriceArgs,
            SharesArgs,
            state::{
                LendingMarket, LiquidityVaultPda, Obligation, ObligationVaultPda, PriceFeed,
                Reserve, ShareMintPda,
            },
        },
        quasar_spl::token::Token,
        quasar_test::Test,
        solana_program_option::COption,
        solana_program_pack::Pack,
        spl_token_interface::state::{Account as TokenState, AccountState, Mint as MintState},
    };

    pub type Pubkey = Address;

    pub const SPL_TOKEN_PROGRAM_ID: Address = Token::ID;
    pub mod system_program {
        use super::Address;
        pub const ID: Address = Address::new_from_array([0; 32]);
    }
    const SYSVAR_OWNER: Address =
        Address::from_str_const("Sysvar1111111111111111111111111111111111111");
    const WALLET_LAMPORTS: u64 = 10_000_000_000;

    /// The program and classic SPL Token. The System Program and the Clock and
    /// Rent sysvars are always there.
    pub fn new_test() -> Test {
        let mut test = Test::new(ID, "quasar_lending");
        test.add_elf(Token::ID, Test::spl_token_elf());
        test
    }

    /// Something `World::add` puts in the test, returning its key.
    pub trait Fixture {
        fn install(self, test: &mut Test) -> Address;
    }

    pub struct Wallet(Option<Address>);

    impl Wallet {
        pub fn new() -> Self {
            Self(None)
        }

        pub fn at(self, key: Address) -> Self {
            Self(Some(key))
        }
    }

    impl Fixture for Wallet {
        fn install(self, test: &mut Test) -> Address {
            let key = self.0.expect("every wallet in these tests has a fixed key");
            test.set(key, system_program::ID, WALLET_LAMPORTS, vec![]);
            key
        }
    }

    pub struct Mint {
        key: Option<Address>,
        authority: Address,
        supply: u64,
        decimals: u8,
    }

    impl Mint {
        pub fn new(authority: Address) -> Self {
            Self {
                key: None,
                authority,
                supply: 0,
                decimals: 6,
            }
        }

        pub fn at(self, key: Address) -> Self {
            Self {
                key: Some(key),
                ..self
            }
        }

        pub fn supply(self, supply: u64) -> Self {
            Self { supply, ..self }
        }

        pub fn decimals(self, decimals: u8) -> Self {
            Self { decimals, ..self }
        }
    }

    impl Fixture for Mint {
        fn install(self, test: &mut Test) -> Address {
            let key = self.key.expect("every mint in these tests has a fixed key");
            let mut data = vec![0; MintState::LEN];
            MintState {
                mint_authority: COption::Some(self.authority),
                supply: self.supply,
                decimals: self.decimals,
                is_initialized: true,
                freeze_authority: COption::None,
            }
            .pack_into_slice(&mut data);
            let lamports = test.rent(MintState::LEN);
            test.set(key, Token::ID, lamports, data);
            key
        }
    }

    pub struct TokenAccount {
        key: Option<Address>,
        mint: Address,
        owner: Address,
        amount: u64,
    }

    impl TokenAccount {
        pub fn new(mint: Address, owner: Address) -> Self {
            Self {
                key: None,
                mint,
                owner,
                amount: 0,
            }
        }

        pub fn at(self, key: Address) -> Self {
            Self {
                key: Some(key),
                ..self
            }
        }

        pub fn amount(self, amount: u64) -> Self {
            Self { amount, ..self }
        }
    }

    impl Fixture for TokenAccount {
        fn install(self, test: &mut Test) -> Address {
            let key = self
                .key
                .expect("every token account in these tests has a fixed key");
            let mut data = vec![0; TokenState::LEN];
            TokenState {
                mint: self.mint,
                owner: self.owner,
                amount: self.amount,
                state: AccountState::Initialized,
                ..TokenState::default()
            }
            .pack_into_slice(&mut data);
            let lamports = test.rent(TokenState::LEN);
            test.set(key, Token::ID, lamports, data);
            key
        }
    }

    /// An instruction's result, with the test it ran in, so balances can be
    /// asserted in a chain.
    pub struct Outcome<'t> {
        test: &'t Test,
        outcome: quasar_test::Outcome,
    }

    impl Outcome<'_> {
        pub fn succeeds(self) -> Self {
            Self {
                outcome: self.outcome.succeeds(),
                ..self
            }
        }

        pub fn fails_with(self, expected: impl Into<ProgramError>) -> Self {
            Self {
                outcome: self.outcome.fails(expected),
                ..self
            }
        }

        pub fn is_err(&self) -> bool {
            !self.outcome.is_ok()
        }

        pub fn has_tokens(self, key: Address, amount: u64) -> Self {
            assert_eq!(self.test.tokens(key), amount, "token balance of {key}");
            self
        }

        /// The account holds no lamports: it was closed. It keeps the 0.1.0
        /// harness's name and chains like the other checks, so it takes
        /// `self`.
        #[allow(clippy::wrong_self_convention)]
        pub fn is_closed(self, key: Address) -> Self {
            assert_eq!(self.test.lamports(&key), 0, "{key} is closed");
            self
        }

        pub fn has_lamports(self, key: Address, lamports: u64) -> Self {
            assert_eq!(self.test.lamports(&key), lamports, "lamports of {key}");
            self
        }
    }

    pub trait World {
        fn add(&mut self, fixture: impl Fixture) -> Address;
        fn send(&mut self, instruction: impl Into<Instruction>) -> Outcome<'_>;
        fn derive_pda<const N: usize>(&self, seeds: Seeds<'_, N>) -> Address;
        fn tokens(&self, key: Address) -> u64;
        fn warp_to_timestamp(&mut self, unix_timestamp: i64);
    }

    impl World for Test {
        fn add(&mut self, fixture: impl Fixture) -> Address {
            fixture.install(self)
        }

        /// Runs the instruction. Every account it names must exist in the
        /// test, so the accounts it will create start as empty system
        /// accounts.
        fn send(&mut self, instruction: impl Into<Instruction>) -> Outcome<'_> {
            let instruction = instruction.into();
            let known: Vec<Address> = self.state().into_iter().map(|(key, ..)| key).collect();
            let skip = [
                Rent::ID,
                Clock::ID,
                Token::ID,
                system_program::ID,
                instruction.program_id,
            ];
            for meta in &instruction.accounts {
                if !known.contains(&meta.pubkey) && !skip.contains(&meta.pubkey) {
                    self.set(meta.pubkey, system_program::ID, 0, vec![]);
                }
            }
            let outcome = self.run(instruction);
            Outcome {
                test: self,
                outcome,
            }
        }

        fn derive_pda<const N: usize>(&self, seeds: Seeds<'_, N>) -> Address {
            seeds.canonical(&ID).unwrap().0
        }

        fn tokens(&self, key: Address) -> u64 {
            TokenState::unpack(self.data(&key))
                .unwrap_or_else(|error| panic!("{key} is not a token account: {error}"))
                .amount
        }

        /// Pins the Clock sysvar account at `unix_timestamp`, keeping its
        /// slot. Clock's layout is the raw little-endian fields: slot,
        /// epoch_start_timestamp, epoch, leader_schedule_epoch,
        /// unix_timestamp.
        fn warp_to_timestamp(&mut self, unix_timestamp: i64) {
            let mut data = self.data(&Clock::ID).to_vec();
            data[32..40].copy_from_slice(&unix_timestamp.to_le_bytes());
            let lamports = self.lamports(&Clock::ID);
            self.set(Clock::ID, SYSVAR_OWNER, lamports, data);
        }
    }

    fn pda<const N: usize>(seeds: Seeds<'_, N>) -> Address {
        seeds.canonical(&ID).unwrap().0
    }

    fn reserve(market: &Address, mint: &Address) -> Address {
        pda(Reserve::seeds(market, mint))
    }

    fn obligation(market: &Address, owner: &Address) -> Address {
        pda(Obligation::seeds(market, owner))
    }

    pub struct InitializeLendingMarketInstruction {
        pub owner: Address,
        pub quote_mint: Address,
        pub market_id: u64,
    }

    impl From<InitializeLendingMarketInstruction> for Instruction {
        fn from(ix: InitializeLendingMarketInstruction) -> Self {
            quasar_lending::initialize_lending_market::instruction(
                (
                    ix.owner,
                    pda(LendingMarket::seeds(&ix.market_id)),
                    ix.quote_mint,
                    system_program::ID,
                ),
                InitializeLendingMarketArgs {
                    market_id: ix.market_id,
                },
            )
        }
    }

    pub struct InitializeReserveInstruction {
        pub owner: Address,
        pub lending_market: Address,
        pub liquidity_mint: Address,
        pub loan_to_value_bps: u16,
        pub liquidation_threshold_bps: u16,
        pub liquidation_bonus_bps: u16,
        pub close_factor_bps: u16,
        pub reserve_factor_bps: u16,
        pub optimal_utilization_bps: u16,
        pub min_borrow_rate_bps: u16,
        pub optimal_borrow_rate_bps: u16,
        pub max_borrow_rate_bps: u16,
        pub max_confidence_bps: u16,
    }

    impl From<InitializeReserveInstruction> for Instruction {
        fn from(ix: InitializeReserveInstruction) -> Self {
            let reserve = reserve(&ix.lending_market, &ix.liquidity_mint);
            quasar_lending::initialize_reserve::instruction(
                (
                    ix.owner,
                    ix.lending_market,
                    reserve,
                    ix.liquidity_mint,
                    pda(LiquidityVaultPda::seeds(&reserve)),
                    pda(ShareMintPda::seeds(&reserve)),
                    pda(PriceFeed::seeds(&ix.lending_market, &ix.liquidity_mint)),
                    Token::ID,
                    system_program::ID,
                ),
                InitializeReserveArgs {
                    loan_to_value_bps: ix.loan_to_value_bps,
                    liquidation_threshold_bps: ix.liquidation_threshold_bps,
                    liquidation_bonus_bps: ix.liquidation_bonus_bps,
                    close_factor_bps: ix.close_factor_bps,
                    reserve_factor_bps: ix.reserve_factor_bps,
                    optimal_utilization_bps: ix.optimal_utilization_bps,
                    min_borrow_rate_bps: ix.min_borrow_rate_bps,
                    optimal_borrow_rate_bps: ix.optimal_borrow_rate_bps,
                    max_borrow_rate_bps: ix.max_borrow_rate_bps,
                    max_confidence_bps: ix.max_confidence_bps,
                },
            )
        }
    }

    pub struct SetPriceInstruction {
        pub owner: Address,
        pub lending_market: Address,
        pub mint: Address,
        pub price_mantissa: i128,
        pub exponent: i32,
        pub confidence: u64,
    }

    impl From<SetPriceInstruction> for Instruction {
        fn from(ix: SetPriceInstruction) -> Self {
            quasar_lending::set_price::instruction(
                (
                    ix.owner,
                    ix.lending_market,
                    pda(PriceFeed::seeds(&ix.lending_market, &ix.mint)),
                    ix.mint,
                    system_program::ID,
                ),
                SetPriceArgs {
                    price_mantissa: ix.price_mantissa,
                    exponent: ix.exponent,
                    confidence: ix.confidence,
                },
            )
        }
    }

    pub struct DepositReserveLiquidityInstruction {
        pub supplier: Address,
        pub reserve: Address,
        pub liquidity_mint: Address,
        pub liquidity_vault: Address,
        pub share_mint: Address,
        pub supplier_liquidity: Address,
        pub supplier_share: Address,
        pub amount: u64,
    }

    impl From<DepositReserveLiquidityInstruction> for Instruction {
        fn from(ix: DepositReserveLiquidityInstruction) -> Self {
            quasar_lending::deposit_reserve_liquidity::instruction(
                (
                    ix.supplier,
                    ix.reserve,
                    ix.liquidity_mint,
                    ix.liquidity_vault,
                    ix.share_mint,
                    ix.supplier_liquidity,
                    ix.supplier_share,
                    Token::ID,
                ),
                AmountArgs { amount: ix.amount },
            )
        }
    }

    pub struct RedeemReserveCollateralInstruction {
        pub supplier: Address,
        pub reserve: Address,
        pub liquidity_mint: Address,
        pub liquidity_vault: Address,
        pub share_mint: Address,
        pub supplier_liquidity: Address,
        pub supplier_share: Address,
        pub shares: u64,
    }

    impl From<RedeemReserveCollateralInstruction> for Instruction {
        fn from(ix: RedeemReserveCollateralInstruction) -> Self {
            quasar_lending::redeem_reserve_collateral::instruction(
                (
                    ix.supplier,
                    ix.reserve,
                    ix.liquidity_mint,
                    ix.liquidity_vault,
                    ix.share_mint,
                    ix.supplier_liquidity,
                    ix.supplier_share,
                    Token::ID,
                ),
                SharesArgs { shares: ix.shares },
            )
        }
    }

    pub struct InitializeObligationInstruction {
        pub owner: Address,
        pub lending_market: Address,
    }

    impl From<InitializeObligationInstruction> for Instruction {
        fn from(ix: InitializeObligationInstruction) -> Self {
            quasar_lending::initialize_obligation::instruction(
                (
                    ix.owner,
                    ix.lending_market,
                    obligation(&ix.lending_market, &ix.owner),
                    system_program::ID,
                ),
                (),
            )
        }
    }

    pub struct DepositObligationCollateralInstruction {
        pub owner: Address,
        pub lending_market: Address,
        pub reserve: Address,
        pub share_mint: Address,
        pub owner_share: Address,
        pub shares: u64,
    }

    impl From<DepositObligationCollateralInstruction> for Instruction {
        fn from(ix: DepositObligationCollateralInstruction) -> Self {
            let obligation = obligation(&ix.lending_market, &ix.owner);
            quasar_lending::deposit_obligation_collateral::instruction(
                (
                    ix.owner,
                    ix.lending_market,
                    obligation,
                    ix.reserve,
                    ix.share_mint,
                    pda(ObligationVaultPda::seeds(&ix.reserve, &obligation)),
                    ix.owner_share,
                    Rent::ID,
                    Token::ID,
                    system_program::ID,
                ),
                SharesArgs { shares: ix.shares },
            )
        }
    }

    pub struct WithdrawObligationCollateralInstruction {
        pub owner: Address,
        pub lending_market: Address,
        pub collateral_reserve: Address,
        pub collateral_price: Address,
        pub share_mint: Address,
        pub borrow_reserve: Address,
        pub borrow_price: Address,
        pub owner_share: Address,
        pub shares: u64,
    }

    impl From<WithdrawObligationCollateralInstruction> for Instruction {
        fn from(ix: WithdrawObligationCollateralInstruction) -> Self {
            let obligation = obligation(&ix.lending_market, &ix.owner);
            quasar_lending::withdraw_obligation_collateral::instruction(
                (
                    ix.owner,
                    ix.lending_market,
                    obligation,
                    ix.collateral_reserve,
                    ix.collateral_price,
                    ix.share_mint,
                    ix.borrow_reserve,
                    ix.borrow_price,
                    pda(ObligationVaultPda::seeds(
                        &ix.collateral_reserve,
                        &obligation,
                    )),
                    ix.owner_share,
                    Token::ID,
                ),
                SharesArgs { shares: ix.shares },
            )
        }
    }

    pub struct BorrowObligationLiquidityInstruction {
        pub owner: Address,
        pub lending_market: Address,
        pub collateral_reserve: Address,
        pub collateral_price: Address,
        pub borrow_reserve: Address,
        pub borrow_price: Address,
        pub liquidity_mint: Address,
        pub liquidity_vault: Address,
        pub owner_liquidity: Address,
        pub amount: u64,
    }

    impl From<BorrowObligationLiquidityInstruction> for Instruction {
        fn from(ix: BorrowObligationLiquidityInstruction) -> Self {
            quasar_lending::borrow_obligation_liquidity::instruction(
                (
                    ix.owner,
                    ix.lending_market,
                    obligation(&ix.lending_market, &ix.owner),
                    ix.collateral_reserve,
                    ix.collateral_price,
                    ix.borrow_reserve,
                    ix.borrow_price,
                    ix.liquidity_mint,
                    ix.liquidity_vault,
                    ix.owner_liquidity,
                    Token::ID,
                ),
                AmountArgs { amount: ix.amount },
            )
        }
    }

    pub struct RepayObligationLiquidityInstruction {
        pub repayer: Address,
        pub obligation: Address,
        pub borrow_reserve: Address,
        pub liquidity_mint: Address,
        pub liquidity_vault: Address,
        pub repayer_liquidity: Address,
        pub amount: u64,
    }

    impl From<RepayObligationLiquidityInstruction> for Instruction {
        fn from(ix: RepayObligationLiquidityInstruction) -> Self {
            quasar_lending::repay_obligation_liquidity::instruction(
                (
                    ix.repayer,
                    ix.obligation,
                    ix.borrow_reserve,
                    ix.liquidity_mint,
                    ix.liquidity_vault,
                    ix.repayer_liquidity,
                    Token::ID,
                ),
                AmountArgs { amount: ix.amount },
            )
        }
    }

    pub struct LiquidateObligationInstruction {
        pub liquidator: Address,
        pub obligation: Address,
        pub lending_market: Address,
        pub collateral_reserve: Address,
        pub collateral_price: Address,
        pub share_mint: Address,
        pub liquidator_collateral: Address,
        pub borrow_reserve: Address,
        pub borrow_price: Address,
        pub liquidity_mint: Address,
        pub liquidity_vault: Address,
        pub liquidator_liquidity: Address,
        pub amount: u64,
    }

    impl From<LiquidateObligationInstruction> for Instruction {
        fn from(ix: LiquidateObligationInstruction) -> Self {
            quasar_lending::liquidate_obligation::instruction(
                (
                    ix.liquidator,
                    ix.obligation,
                    ix.lending_market,
                    ix.collateral_reserve,
                    ix.collateral_price,
                    ix.share_mint,
                    pda(ObligationVaultPda::seeds(
                        &ix.collateral_reserve,
                        &ix.obligation,
                    )),
                    ix.liquidator_collateral,
                    ix.borrow_reserve,
                    ix.borrow_price,
                    ix.liquidity_mint,
                    ix.liquidity_vault,
                    ix.liquidator_liquidity,
                    Token::ID,
                ),
                AmountArgs { amount: ix.amount },
            )
        }
    }

    pub struct CloseObligationInstruction {
        pub owner: Address,
        pub lending_market: Address,
    }

    impl From<CloseObligationInstruction> for Instruction {
        fn from(ix: CloseObligationInstruction) -> Self {
            quasar_lending::close_obligation::instruction(
                (
                    ix.owner,
                    ix.lending_market,
                    obligation(&ix.lending_market, &ix.owner),
                ),
                (),
            )
        }
    }
}
