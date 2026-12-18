//! Kani harnesses for the managed-fund program (`finance/managed-fund`).
//!
//! Inspired by aeyakovenko/percolator, which uses the Kani model checker to
//! check the arithmetic of a DeFi engine's pure numeric core. Kani marks a
//! harness with `#[kani::proof]`, which is why the crate is `kani-proofs` and
//! the harnesses are named `proof_*`; each one is a model check over every value
//! of the inputs it declares.
//!
//! The program is an ERC4626-style share vault: depositors mint share tokens
//! against the fund's net asset value, and withdrawals burn shares for a
//! proportional slice of every vault balance. A manager fee mints a small slice
//! of shares over time, rounded up. Token movement is via SPL CPIs Kani cannot symbolically
//! execute, but the share math (`deposit`, `withdraw`, `collect_fees`) is pure
//! integer arithmetic. This crate reproduces it faithfully and checks the
//! invariants the fund's solvency rests on.
//!
//! The program prices shares and pays withdrawals from the holdings it has
//! recorded (`Fund::usdc_holdings` and `asset_holdings`), never from the
//! vaults' token balances, so tokens donated straight into a vault are outside
//! the fund. The harnesses model a vault as a (recorded, balance) pair and check
//! what that buys: payouts never exceed the real balance, and a donation cannot
//! dilute the next depositor.
//!
//! Valuation converts between an asset's minor units and USDC minor units
//! through the asset's decimals and the Pyth feed's exponent, and `rebalance`
//! sizes its trade from those values. The harnesses check that the conversion
//! never sells more than the trade it was asked for, and that a rebalance
//! trade never pushes either asset past its target.
//!
//! Nonlinear 128-bit harnesses use bounded model checking (small symbolic
//! inputs), as percolator does; the share identities are scale-invariant.

#![cfg_attr(kani, allow(dead_code))]

/// `floor((a*b)/d)`, `None` on overflow / zero divisor.
pub fn mul_div_floor(a: u128, b: u128, d: u128) -> Option<u128> {
    if d == 0 {
        return None;
    }
    a.checked_mul(b)?.checked_div(d)
}

/// `ceil((a*b)/d)`, `None` on overflow / zero divisor.
pub fn mul_div_ceil(a: u128, b: u128, d: u128) -> Option<u128> {
    if d == 0 {
        return None;
    }
    Some(a.checked_mul(b)?.div_ceil(d))
}

/// Shares minted to the manager for `elapsed` seconds of the annual fee:
/// `ceil(total_shares * fee_bps * elapsed / (10_000 * SECONDS_PER_YEAR))`,
/// the formula `handle_collect_fees` applies. The fee is owed to the manager,
/// so a fraction of a share rounds up to a whole one.
pub fn fee_shares(
    total_shares: u64,
    fee_bps: u16,
    elapsed: u64,
    seconds_per_year: u64,
) -> Option<u64> {
    let denominator = 10_000u128.checked_mul(seconds_per_year as u128)?;
    let numerator_factor = (fee_bps as u128).checked_mul(elapsed as u128)?;
    mul_div_ceil(total_shares as u128, numerator_factor, denominator)?
        .try_into()
        .ok()
}

/// Proportional withdrawal from one vault's recorded holding:
/// `floor(holding * shares / total)` — the formula `handle_withdraw` applies to
/// the USDC leg and to every basket asset.
pub fn withdraw_amount(balance: u64, shares_burned: u64, total_shares: u64) -> Option<u64> {
    mul_div_floor(balance as u128, shares_burned as u128, total_shares as u128)?
        .try_into()
        .ok()
}

/// Shares a fund's first deposit counts in the supply and mints to nobody
/// (`MINIMUM_SHARES` in `state/fund.rs`).
pub const MINIMUM_SHARES: u64 = 1_000;

/// The shares a deposit creates, as `(minted, issued)`: `minted` go to the
/// depositor and `issued` are added to `Fund::total_shares`. `None` when
/// `handle_deposit` refuses the deposit.
///
/// `value_added` is what the deposit added to the fund: the assets its swaps
/// bought, valued at the oracle price and rounded down, plus the USDC no swap
/// spent. A swap may deliver up to `max_slippage_bps` less than the oracle
/// price says, so `value_added` can be below `usdc_amount`.
///
/// A later deposit mints and issues `floor(value_added * total_shares / nav)`,
/// where `nav` is the fund's value before the deposit, from recorded holdings.
/// The first deposit (`total_shares == 0`) has no other holders and is priced
/// 1:1 on the USDC sent: it issues `usdc_amount` shares and mints all but
/// `locked` of them, so `locked` shares are in the supply and held by nobody.
/// Either way a deposit that would mint the depositor no shares is refused
/// (`ZeroSharesMinted`, or `FirstDepositTooSmall` when the first deposit is
/// below `locked`).
///
/// `locked` is a parameter so the bounded harnesses can check every small
/// value of it; the program's is `MINIMUM_SHARES`.
pub fn deposit_shares_for_value(
    usdc_amount: u64,
    value_added: u64,
    total_shares: u64,
    nav: u64,
    locked: u64,
) -> Option<(u64, u64)> {
    let (minted, issued) = if total_shares == 0 {
        (usdc_amount.checked_sub(locked)?, usdc_amount)
    } else {
        let shares: u64 = mul_div_floor(value_added as u128, total_shares as u128, nav as u128)?
            .try_into()
            .ok()?;
        (shares, shares)
    };
    if minted == 0 {
        return None;
    }
    Some((minted, issued))
}

/// `deposit_shares_for_value` for a deposit whose swaps filled at the oracle
/// price, so the value added is the USDC sent.
pub fn deposit_shares_locking(
    usdc_amount: u64,
    total_shares: u64,
    nav: u64,
    locked: u64,
) -> Option<(u64, u64)> {
    deposit_shares_for_value(usdc_amount, usdc_amount, total_shares, nav, locked)
}

/// `deposit_shares_locking` with the program's `MINIMUM_SHARES`: what
/// `handle_deposit` computes when the swaps fill at the oracle price.
pub fn deposit_shares(usdc_amount: u64, total_shares: u64, nav: u64) -> Option<(u64, u64)> {
    deposit_shares_locking(usdc_amount, total_shares, nav, MINIMUM_SHARES)
}

/// `numerator * 10^power / denominator`, floored, for a power of either sign
/// (`mul_pow10_div` in `oracle.rs`).
pub fn mul_pow10_div(numerator: u128, power: i32, denominator: u128) -> Option<u128> {
    let scale = 10u128.checked_pow(power.unsigned_abs())?;
    if power >= 0 {
        numerator.checked_mul(scale)?.checked_div(denominator)
    } else {
        numerator.checked_div(denominator.checked_mul(scale)?)
    }
}

/// USDC minor units that `amount` asset minor units are worth:
/// `amount * price * 10^(usdc_decimals + exponent - asset_decimals)`, floored
/// (`asset_value_in_usdc`).
pub fn asset_value_in_usdc(
    amount: u128,
    price: u128,
    exponent: i32,
    asset_decimals: u8,
    usdc_decimals: u8,
) -> Option<u128> {
    let power = usdc_decimals as i32 + exponent - asset_decimals as i32;
    mul_pow10_div(amount.checked_mul(price)?, power, 1)
}

/// `numerator * 10^power / denominator`, rounded up (`mul_pow10_div_ceil` in
/// `oracle.rs`).
pub fn mul_pow10_div_ceil(numerator: u128, power: i32, denominator: u128) -> Option<u128> {
    let scale = 10u128.checked_pow(power.unsigned_abs())?;
    let (numerator, denominator) = if power >= 0 {
        (numerator.checked_mul(scale)?, denominator)
    } else {
        (numerator, denominator.checked_mul(scale)?)
    };
    if denominator == 0 {
        return None;
    }
    Some(numerator.div_ceil(denominator))
}

/// `asset_value_in_usdc`, rounded up (`asset_value_in_usdc_rounded_up`): how
/// `handle_deposit` values each asset in the NAV it prices shares against.
pub fn asset_value_in_usdc_rounded_up(
    amount: u128,
    price: u128,
    exponent: i32,
    asset_decimals: u8,
    usdc_decimals: u8,
) -> Option<u128> {
    let power = usdc_decimals as i32 + exponent - asset_decimals as i32;
    mul_pow10_div_ceil(amount.checked_mul(price)?, power, 1)
}

/// `share_bps` of what `amount` asset minor units are worth in USDC minor
/// units, rounded up in one division (`asset_value_share_in_usdc_rounded_up`):
/// the minimum `handle_rebalance` accepts from its sell leg, with `share_bps`
/// the part of the value its slippage tolerance keeps.
pub fn asset_value_share_in_usdc_rounded_up(
    amount: u128,
    price: u128,
    exponent: i32,
    asset_decimals: u8,
    usdc_decimals: u8,
    share_bps: u128,
) -> Option<u128> {
    let power = usdc_decimals as i32 + exponent - asset_decimals as i32;
    mul_pow10_div_ceil(
        amount.checked_mul(price)?.checked_mul(share_bps)?,
        power,
        10_000,
    )
}

/// Asset minor units that `usdc_amount` USDC minor units buys at the oracle
/// price, floored (`usdc_to_asset_amount`).
pub fn usdc_to_asset_amount(
    usdc_amount: u128,
    price: u128,
    exponent: i32,
    asset_decimals: u8,
    usdc_decimals: u8,
) -> Option<u128> {
    let power = asset_decimals as i32 - exponent - usdc_decimals as i32;
    mul_pow10_div(usdc_amount, power, price)
}

/// The value `handle_rebalance` trades: the smaller of how far the sell asset
/// sits above its target and how far the buy asset sits below its own.
/// `None` when either gap is zero, where the handler refuses.
pub fn rebalance_trade_value(
    sell_value: u128,
    sell_target: u128,
    buy_value: u128,
    buy_target: u128,
) -> Option<u128> {
    let excess = sell_value.saturating_sub(sell_target);
    let shortfall = buy_target.saturating_sub(buy_value);
    if excess == 0 || shortfall == 0 {
        return None;
    }
    Some(excess.min(shortfall))
}

/// What an attacker and a victim each walk away with after the inflation
/// attack made through `deposit`, in a USDC-only fund.
pub struct InflationOutcome {
    pub attacker_out: u64,
    pub victim_out: u64,
}

/// The attacker opens the fund with `opening`, adds `gift` to the recorded NAV
/// for no shares, the victim deposits `victim_deposit`, then the victim and the
/// attacker each redeem every share they hold. `locked` shares of the opening
/// deposit belong to nobody. A victim whose deposit is refused keeps it.
pub fn inflation_attack(
    opening: u64,
    gift: u64,
    victim_deposit: u64,
    locked: u64,
) -> Option<InflationOutcome> {
    let (attacker_shares, mut supply) = deposit_shares_locking(opening, 0, 0, locked)?;
    let mut nav = opening.checked_add(gift)?;

    let victim_out = match deposit_shares_locking(victim_deposit, supply, nav, locked) {
        Some((victim_shares, issued)) => {
            nav = nav.checked_add(victim_deposit)?;
            supply = supply.checked_add(issued)?;
            let out = withdraw_amount(nav, victim_shares, supply)?;
            nav -= out;
            supply -= victim_shares;
            out
        }
        None => victim_deposit,
    };
    let attacker_out = withdraw_amount(nav, attacker_shares, supply)?;
    Some(InflationOutcome {
        attacker_out,
        victim_out,
    })
}

// ===========================================================================
// 1. Withdrawal solvency
// ===========================================================================

/// A withdrawal can never take more of any vault balance than it holds. Because
/// the burned shares are at most the total supply, the proportional slice
/// `floor(balance * shares / total)` is `<= balance`. This holds for the USDC
/// leg and for every in-kind asset leg, so a withdrawal can never overdraw a
/// vault — the core solvency property.
#[cfg(kani)]
#[kani::proof]
#[kani::solver(cadical)]
fn proof_withdraw_within_balance() {
    let balance: u64 = kani::any();
    let shares_burned: u64 = kani::any();
    let total_shares: u64 = kani::any();

    // Bounded model checking (nonlinear `balance * shares`, symbolic divisor
    // `total_shares`).
    kani::assume(balance as u128 <= 255);
    kani::assume(total_shares >= 1 && total_shares <= 255);
    kani::assume(shares_burned <= total_shares); // can't burn more than supply

    let out = withdraw_amount(balance, shares_burned, total_shares).expect("computes");
    assert!(out <= balance);
    // And withdrawing the entire supply takes exactly the whole balance.
    if shares_burned == total_shares {
        assert_eq!(out, balance);
    }
}

// ===========================================================================
// 2. Deposit -> withdraw round-trip cannot extract value
// ===========================================================================

/// In a USDC-only vault (NAV == vault USDC, no basket assets), depositing and
/// immediately withdrawing the minted shares never returns more USDC than was
/// deposited. Both legs floor in the program's favour, so a deposit/withdraw
/// round-trip is never profitable — there is no rounding attack that mints
/// shares worth more than they cost.
#[cfg(kani)]
#[kani::proof]
#[kani::solver(cadical)]
fn proof_deposit_withdraw_cannot_extract() {
    let amount: u64 = kani::any();
    let total_shares: u64 = kani::any();
    let nav: u64 = kani::any(); // == vault USDC balance for a USDC-only vault

    // Bounded model checking; an established vault has positive supply and NAV.
    kani::assume(amount <= 31);
    kani::assume(total_shares >= 1 && total_shares <= 31);
    kani::assume(nav >= 1 && nav <= 31);

    // A deposit worth less than one share is refused: nothing to round-trip.
    let Some((minted, issued)) = deposit_shares(amount, total_shares, nav) else {
        return;
    };
    assert!(minted >= 1 && minted == issued);

    // State after the deposit.
    let new_total = (total_shares as u128) + (minted as u128);
    let new_vault = (nav as u128) + (amount as u128);

    // Withdraw exactly the freshly minted shares.
    let back = mul_div_floor(new_vault, minted as u128, new_total).expect("computes");
    assert!(back <= amount as u128); // round-trip never profitable
}

// ===========================================================================
// 3. Recorded holdings never exceed the vault's balance
// ===========================================================================

/// One vault as the program sees it (`recorded`) and as the token program does
/// (`balance`). A deposit adds to both, a donation adds to the balance only, and
/// a withdrawal pays `withdraw_amount` of the recorded holding out of both. If
/// `recorded <= balance` holds before each step it holds after it, and every
/// payout is covered by the real balance: the program can never promise tokens
/// the vault does not hold, however much is donated.
#[cfg(kani)]
#[kani::proof]
#[kani::solver(cadical)]
fn proof_recorded_holdings_never_exceed_balance() {
    let recorded: u64 = kani::any();
    let balance: u64 = kani::any();
    let deposit: u64 = kani::any();
    let donation: u64 = kani::any();
    let shares_burned: u64 = kani::any();
    let total_shares: u64 = kani::any();

    kani::assume(recorded <= balance && balance <= 255);
    kani::assume(deposit <= 255 && donation <= 255);
    kani::assume(total_shares >= 1 && total_shares <= 255);
    kani::assume(shares_burned <= total_shares);

    // Deposit: the swap output is recorded and lands in the vault.
    let recorded = recorded + deposit;
    let balance = balance + deposit;
    assert!(recorded <= balance);

    // Donation: tokens land in the vault and nothing is recorded.
    let balance = balance + donation;
    assert!(recorded <= balance);

    // Withdrawal: paid from the recorded holding, out of the real balance.
    let payout = withdraw_amount(recorded, shares_burned, total_shares).expect("computes");
    assert!(payout <= recorded);
    assert!(payout <= balance);
    assert!(recorded - payout <= balance - payout);
}

// ===========================================================================
// 4. A donation cannot dilute the next deposit
// ===========================================================================

/// The inflation attack against recorded holdings, in a USDC-only vault: an
/// attacker's first deposit opens the fund at one share per minor unit, a
/// donation of any size lands in the vault, and then the victim deposits. The
/// donation is not in the recorded NAV, so the victim's shares equal
/// their deposit, the same as with no donation, and withdrawing them returns
/// every minor unit.
#[cfg(kani)]
#[kani::proof]
#[kani::solver(cadical)]
fn proof_donation_cannot_dilute_next_deposit() {
    let attacker_deposit: u64 = kani::any();
    let donation: u64 = kani::any();
    let victim_deposit: u64 = kani::any();
    let locked: u64 = kani::any();

    kani::assume(locked <= 7);
    kani::assume(attacker_deposit > locked && attacker_deposit <= 31);
    kani::assume(victim_deposit >= 1 && victim_deposit <= 31);

    let (_attacker_shares, supply) =
        deposit_shares_locking(attacker_deposit, 0, 0, locked).expect("accepted");
    let recorded = attacker_deposit;
    let _balance = recorded as u128 + donation as u128; // counted nowhere below

    let (victim_shares, issued) =
        deposit_shares_locking(victim_deposit, supply, recorded, locked).expect("accepted");
    assert_eq!(victim_shares, victim_deposit);

    let total = supply + issued;
    let back = withdraw_amount(recorded + victim_deposit, victim_shares, total).expect("computes");
    assert_eq!(back, victim_deposit);
}

// ===========================================================================
// 4b. Inflating the share price through deposits costs more than it takes
// ===========================================================================

/// An accepted deposit always mints its depositor at least one share, and never
/// overpays by a whole share: `amount < (minted + 1) * nav / total_shares`. So
/// the most a deposit can give away to the other holders by rounding is under
/// one share's price, and a deposit worth less than a share (which would give
/// away all of itself) is refused.
#[cfg(kani)]
#[kani::proof]
#[kani::solver(cadical)]
fn proof_deposit_overpays_by_less_than_one_share() {
    let amount: u64 = kani::any();
    let total_shares: u64 = kani::any();
    let nav: u64 = kani::any();

    kani::assume(amount <= 31);
    kani::assume(total_shares >= 1 && total_shares <= 31);
    kani::assume(nav >= 1 && nav <= 31);

    match deposit_shares(amount, total_shares, nav) {
        Some((minted, issued)) => {
            assert!(minted >= 1 && minted == issued);
            // minted <= amount * total / nav < minted + 1
            assert!((minted as u128) * (nav as u128) <= (amount as u128) * (total_shares as u128));
            assert!(
                (amount as u128) * (total_shares as u128) < (minted as u128 + 1) * (nav as u128)
            );
        }
        // A refused deposit is worth less than one share.
        None => assert!((amount as u128) * (total_shares as u128) < nav as u128),
    }
}

/// A deposit whose swaps deliver less than the oracle price says does not
/// lower what the shares already in the supply are worth. The fund's value
/// goes from `nav` to `nav + value_added` and the supply from `total_shares`
/// to `total_shares + minted`, and the value per earlier share does not fall:
/// `(nav + value_added) / (total_shares + minted) >= nav / total_shares`.
///
/// Pricing the shares on `usdc_amount` instead breaks this whenever the swaps
/// lose value, which the unit test
/// `shares_priced_on_usdc_sent_dilute_the_holders` shows with numbers.
#[cfg(kani)]
#[kani::proof]
#[kani::solver(cadical)]
fn proof_deposit_slippage_is_not_shared_with_holders() {
    let usdc_amount: u64 = kani::any();
    let value_added: u64 = kani::any();
    let total_shares: u64 = kani::any();
    let nav: u64 = kani::any();

    kani::assume(usdc_amount <= 31);
    // Slippage only loses value: the swaps deliver at most the oracle value
    // of the USDC spent.
    kani::assume(value_added <= usdc_amount);
    kani::assume(total_shares >= 1 && total_shares <= 31);
    kani::assume(nav >= 1 && nav <= 31);

    let Some((minted, issued)) =
        deposit_shares_for_value(usdc_amount, value_added, total_shares, nav, MINIMUM_SHARES)
    else {
        return;
    };
    assert!(minted >= 1 && minted == issued);

    // (nav + value_added) * total_shares >= nav * (total_shares + minted)
    let value_after = nav as u128 + value_added as u128;
    let supply_after = total_shares as u128 + minted as u128;
    assert!(value_after * total_shares as u128 >= nav as u128 * supply_after);
}

/// The inflation attack made through `deposit` itself. The attacker opens the
/// fund, then raises the recorded NAV by `gift` without receiving shares for
/// it. That is the most any run of deposits can do: each deposit's rounding
/// overpayment is a gift of under one share's price, and a deposit worth less
/// than one share, which `deposit_shares_locking` refuses, would be a gift of
/// all of itself, free to an attacker holding the whole supply. A victim then deposits, and both redeem
/// everything they hold.
///
/// With at least one share locked out of the attacker's hands:
///
/// - the attacker never ends with more than they put in;
/// - the victim loses less than two shares at the price the attacker set,
///   `(opening + gift) / opening`: one share's worth to each of the two
///   floors, the mint and the redemption; and
/// - the attacker's loss and the victim's together are at least `locked`
///   shares at that price. So to take `x` from a victim the attacker must set
///   a price above `x / 2` and lose more than `(locked - 2) * x / 2`: with
///   the program's 1,000 locked shares, about five hundred times what the
///   victim loses.
///
/// `inflation_attack_pays_without_locked_shares` below is the same sequence
/// with nothing locked, where the attacker takes the victim's whole deposit.
#[cfg(kani)]
#[kani::proof]
#[kani::solver(cadical)]
fn proof_inflating_share_price_costs_more_than_it_takes() {
    let opening: u64 = kani::any();
    let gift: u64 = kani::any();
    let victim_deposit: u64 = kani::any();
    let locked: u64 = kani::any();

    kani::assume(locked >= 1 && locked <= 3);
    kani::assume(opening > locked && opening <= 7);
    kani::assume(gift <= 31);
    kani::assume(victim_deposit <= 31);

    let outcome = inflation_attack(opening, gift, victim_deposit, locked).expect("computes");
    let attacker_in = opening + gift;
    assert!(outcome.attacker_out <= attacker_in);
    assert!(outcome.victim_out <= victim_deposit);

    // Compared as cross-products against the share price `attacker_in / opening`.
    let attacker_loss = (attacker_in - outcome.attacker_out) as u128;
    let victim_loss = (victim_deposit - outcome.victim_out) as u128;
    let (opening, attacker_in, locked) = (opening as u128, attacker_in as u128, locked as u128);
    assert!(victim_loss * opening < 2 * attacker_in);
    assert!((attacker_loss + victim_loss) * opening >= locked * attacker_in);
}

// ===========================================================================
// 5. Manager fee dilution is bounded
// ===========================================================================

/// The time-based manager fee mints
/// `fee_shares = ceil(total_shares * fee_bps * elapsed / (10_000 * SECONDS_PER_YEAR))`.
/// Over at most one year (`elapsed <= SECONDS_PER_YEAR`) with a valid fee rate
/// (`fee_bps <= 10_000`), the combined numerator factor `fee_bps * elapsed` is
/// `<= 10_000 * SECONDS_PER_YEAR`, so the exact quotient is `<= total_shares`,
/// and rounding it up to a whole share cannot pass an integer bound: the
/// manager can never mint more than a 100%-per-year dilution. Modelled with the
/// combined `numerator_factor <= denominator` (the constraint the two bounds
/// imply). The rounding itself is checked too: the fee is never below the exact
/// quotient, and never more than one share above it.
#[cfg(kani)]
#[kani::proof]
#[kani::solver(cadical)]
fn proof_fee_shares_bounded_by_supply() {
    let total_shares: u64 = kani::any();
    let numerator_factor: u128 = kani::any(); // fee_bps * elapsed
    let denominator: u128 = kani::any(); // 10_000 * SECONDS_PER_YEAR

    kani::assume(total_shares as u128 <= 255);
    kani::assume(denominator >= 1 && denominator <= 255);
    // fee_bps <= 10_000 and elapsed <= SECONDS_PER_YEAR together give:
    kani::assume(numerator_factor <= denominator);

    let fee_shares =
        mul_div_ceil(total_shares as u128, numerator_factor, denominator).expect("computes");
    assert!(fee_shares <= total_shares as u128); // <= 100%/year dilution

    // Rounds up: at least the exact quotient, and less than one share over it.
    let exact_floor =
        mul_div_floor(total_shares as u128, numerator_factor, denominator).expect("computes");
    assert!(fee_shares >= exact_floor);
    assert!(fee_shares <= exact_floor + 1);
    assert!(fee_shares * denominator >= total_shares as u128 * numerator_factor);
}

// ===========================================================================
// 6. Unit conversion never sells more than the trade
// ===========================================================================

/// `rebalance` converts its trade value into an amount of the sell asset, then
/// floors the sale's minimum output by valuing that amount back. Across every
/// combination of decimals and exponent in range, the amount sold is never
/// worth more than the trade value, so flooring cannot make a rebalance sell
/// past the asset's target.
#[cfg(kani)]
#[kani::proof]
#[kani::solver(cadical)]
fn proof_sell_amount_never_worth_more_than_trade() {
    let trade: u128 = kani::any();
    let price: u128 = kani::any();
    let exponent: i32 = kani::any();
    let asset_decimals: u8 = kani::any();
    let usdc_decimals: u8 = kani::any();

    kani::assume(trade <= 255);
    kani::assume(price >= 1 && price <= 255);
    kani::assume(exponent >= -3 && exponent <= 0);
    kani::assume(asset_decimals <= 3 && usdc_decimals <= 3);

    let amount = usdc_to_asset_amount(trade, price, exponent, asset_decimals, usdc_decimals)
        .expect("computes");
    let worth = asset_value_in_usdc(amount, price, exponent, asset_decimals, usdc_decimals)
        .expect("computes");
    assert!(worth <= trade);
}

// ===========================================================================
// 7. A rebalance trade never overshoots a target
// ===========================================================================

/// The trade is the smaller of the two gaps, so after it the sell asset is
/// still at or above its target and the buy asset at or below its own, valued
/// at the same prices. A rebalance therefore only ever closes gaps, and once it
/// has closed one there is nothing left to trade on that side: a caller cannot
/// trade the fund back and forth.
#[cfg(kani)]
#[kani::proof]
fn proof_rebalance_trade_never_overshoots() {
    let sell_value: u128 = kani::any();
    let sell_target: u128 = kani::any();
    let buy_value: u128 = kani::any();
    let buy_target: u128 = kani::any();

    kani::assume(sell_value <= u64::MAX as u128 && sell_target <= u64::MAX as u128);
    kani::assume(buy_value <= u64::MAX as u128 && buy_target <= u64::MAX as u128);

    if let Some(trade) = rebalance_trade_value(sell_value, sell_target, buy_value, buy_target) {
        assert!(trade > 0);
        assert!(sell_value - trade >= sell_target);
        assert!(buy_value + trade <= buy_target);
        // Valued again, at least one side has no gap left.
        let again = rebalance_trade_value(
            sell_value - trade,
            sell_target,
            buy_value + trade,
            buy_target,
        );
        assert!(again.is_none());
    }
}

// ===========================================================================
// 8. Deposit's NAV is never understated
// ===========================================================================

/// `handle_deposit` values each asset rounding up. The rounded-up value is the
/// exact value's ceiling: never below the floored value and at most one minor
/// unit above it. A NAV that is not understated mints a depositor no more
/// shares than the floored NAV would, so the rounding goes against the
/// depositor and never against the holders already in the fund.
#[cfg(kani)]
#[kani::proof]
#[kani::solver(cadical)]
fn proof_deposit_nav_rounds_against_the_depositor() {
    let amount: u128 = kani::any();
    let price: u128 = kani::any();
    let exponent: i32 = kani::any();
    let asset_decimals: u8 = kani::any();
    let usdc_decimals: u8 = kani::any();
    let usdc_amount: u64 = kani::any();
    let total_shares: u64 = kani::any();

    kani::assume(amount >= 1 && amount <= 255);
    kani::assume(price >= 1 && price <= 255);
    kani::assume(exponent >= -3 && exponent <= 0);
    kani::assume(asset_decimals <= 3 && usdc_decimals <= 3);
    kani::assume(usdc_amount <= 31 && total_shares >= 1 && total_shares <= 31);

    let floored = asset_value_in_usdc(amount, price, exponent, asset_decimals, usdc_decimals)
        .expect("computes");
    let rounded_up =
        asset_value_in_usdc_rounded_up(amount, price, exponent, asset_decimals, usdc_decimals)
            .expect("computes");
    assert!(rounded_up >= floored);
    assert!(rounded_up <= floored + 1);

    if floored > 0 {
        // A refused deposit mints nothing.
        let minted = |nav: u128| {
            deposit_shares(usdc_amount, total_shares, nav as u64).map_or(0, |(minted, _)| minted)
        };
        assert!(minted(rounded_up) <= minted(floored));
    }
}

// ===========================================================================
// 9. Rebalance's sell floor is never looser than its tolerance
// ===========================================================================

/// `handle_rebalance` refuses a sale that pays less than `share_bps` of the
/// oracle value of what it sells. The floor is that product rounded up in one
/// division, so it is never below the exact figure and less than one minor
/// unit above it, and never below the floor the handler used to take by
/// flooring the value and then the share.
///
/// The scale is fixed at a negative power of ten, `10^-3` (one-decimal USDC,
/// a two-decimal asset, exponent -2), the sign every real feed gives (six-
/// decimal USDC, an eight-decimal asset and exponent -8 is `10^-10`): with a
/// symbolic power the solver divides by a symbolic denominator and does not
/// finish.
#[cfg(kani)]
#[kani::proof]
#[kani::solver(cadical)]
fn proof_sell_floor_rounds_in_the_funds_favour() {
    let amount: u128 = kani::any();
    let price: u128 = kani::any();
    let share_bps: u128 = kani::any();

    kani::assume(amount >= 1 && amount <= 255);
    kani::assume(price >= 1 && price <= 255);
    // `MAX_SLIPPAGE_BPS` is 1_000, so the tolerance keeps 90% to 100%.
    kani::assume(share_bps >= 9_000 && share_bps <= 10_000);

    let (exponent, asset_decimals, usdc_decimals) = (-2, 2, 1);
    let floor = asset_value_share_in_usdc_rounded_up(
        amount,
        price,
        exponent,
        asset_decimals,
        usdc_decimals,
        share_bps,
    )
    .expect("computes");

    // The exact figure as a fraction: amount * price * share_bps / (10_000 * 10^3).
    let numerator = amount * price * share_bps;
    let denominator = 10_000 * 1_000;
    assert!(floor * denominator >= numerator);
    assert!(floor * denominator < numerator + denominator);

    let value = asset_value_in_usdc(amount, price, exponent, asset_decimals, usdc_decimals)
        .expect("computes");
    let floored_twice = mul_div_floor(value, share_bps, 10_000).expect("computes");
    assert!(floor >= floored_twice);
}

// ===========================================================================
// Plain unit tests.
// ===========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn withdraw_proportional() {
        // Burn half the supply -> get half the balance.
        assert_eq!(withdraw_amount(1000, 50, 100).unwrap(), 500);
        // Burn all -> get all.
        assert_eq!(withdraw_amount(1000, 100, 100).unwrap(), 1000);
    }

    #[test]
    fn deposit_first_is_one_to_one_and_locks_the_minimum() {
        // 1 USDC opens a supply of 1,000,000 shares; the depositor holds all
        // but the locked 1,000.
        assert_eq!(deposit_shares(1_000_000, 0, 0), Some((999_000, 1_000_000)));
        // A first deposit that would leave its depositor no shares is refused.
        assert_eq!(deposit_shares(MINIMUM_SHARES, 0, 0), None);
        assert_eq!(deposit_shares(MINIMUM_SHARES - 1, 0, 0), None);
        assert_eq!(deposit_shares(MINIMUM_SHARES + 1, 0, 0), Some((1, 1_001)));
    }

    #[test]
    fn deposit_worth_less_than_a_share_is_refused() {
        // 1,000 shares against a NAV of 2,000: a share is worth 2.
        assert_eq!(deposit_shares(1, 1_000, 2_000), None);
        assert_eq!(deposit_shares(2, 1_000, 2_000), Some((1, 1)));
    }

    #[test]
    fn inflation_attack_pays_without_locked_shares() {
        // The same sequence with nothing locked and zero-share deposits
        // accepted, computed by hand: the attacker holds the whole supply of
        // one share, makes it worth 1,000 USDC and one minor unit with deposits
        // that mint nothing, and the victim's 1,000 USDC is worth less than a
        // share, so it mints zero shares and the victim redeems nothing.
        let (attacker_shares, supply) = deposit_shares_locking(1, 0, 0, 0).unwrap();
        assert_eq!((attacker_shares, supply), (1, 1));
        let nav = 1 + 1_000_000_000u64; // the gift cost the attacker nothing: they own every share
        let victim_shares = mul_div_floor(1_000_000_000, supply as u128, nav as u128).unwrap();
        assert_eq!(victim_shares, 0);
        let attacker_out = withdraw_amount(nav + 1_000_000_000, attacker_shares, supply).unwrap();
        assert_eq!(attacker_out, 2_000_000_001); // their own 1,000.000001 USDC and the victim's 1,000
    }

    #[test]
    fn inflation_attack_costs_the_attacker_with_locked_shares() {
        // The same attack on the fixed program: the smallest opening deposit
        // leaves the attacker one share of 1,001, so a gift of 1,000 USDC is
        // almost all given to the locked shares.
        let outcome = inflation_attack(
            MINIMUM_SHARES + 1,
            1_000_000_000,
            1_000_000_000,
            MINIMUM_SHARES,
        )
        .unwrap();
        // The victim's rounding loss is under two shares' price (about 1 USDC each).
        assert!(1_000_000_000 - outcome.victim_out < 2_000_000);
        // The attacker gets back about a thousandth of what they put in.
        assert!(outcome.attacker_out < 2_000_000);
    }

    #[test]
    fn donation_does_not_dilute_next_deposit() {
        // The attack from the book: the smallest opening deposit, 1,000 USDC donated
        // (and not recorded), then a 1,000 USDC deposit.
        let (attacker, supply) = deposit_shares(1_001, 0, 0).unwrap();
        assert_eq!(attacker, 1);
        let (victim, issued) = deposit_shares(1_000_000_000, supply, 1_001).unwrap();
        assert_eq!(victim, 1_000_000_000);
        let back = withdraw_amount(1_001 + 1_000_000_000, victim, supply + issued).unwrap();
        assert_eq!(back, 1_000_000_000);
    }

    #[test]
    fn deposit_nav_rounds_up() {
        // 333,333 NVDAx minor units at $180 (exponent -8, eight decimals) are
        // worth 599,999.4 USDC minor units: 599,999 floored, 600,000 rounded up.
        assert_eq!(
            asset_value_in_usdc(333_333, 18_000_000_000, -8, 8, 6).unwrap(),
            599_999
        );
        assert_eq!(
            asset_value_in_usdc_rounded_up(333_333, 18_000_000_000, -8, 8, 6).unwrap(),
            600_000
        );
        // An exact value is unchanged.
        assert_eq!(
            asset_value_in_usdc_rounded_up(300_000_000, 18_000_000_000, -8, 8, 6).unwrap(),
            540_000_000
        );
        // With 160,000 TSLAx minor units worth exactly 400,000, a second 1 USDC
        // deposit adds 999,999 of value (its NVDAx is worth 599,999.4,
        // floored). Against the rounded-up NAV of 1,000,000 it mints 999,999
        // shares; against the floored 999,999 it would mint 1,000,000.
        assert_eq!(
            deposit_shares_for_value(1_000_000, 999_999, 1_000_000, 1_000_000, MINIMUM_SHARES),
            Some((999_999, 999_999))
        );
        assert_eq!(
            deposit_shares_for_value(1_000_000, 999_999, 1_000_000, 999_999, MINIMUM_SHARES),
            Some((1_000_000, 1_000_000))
        );
    }

    /// The numbers from the LiteSVM test
    /// `test_deposit_prices_shares_on_value_received`: a fund worth 900 USDC
    /// with 900,000,000 shares takes a 100 USDC deposit whose swaps deliver
    /// 99.0099 USDC of value.
    #[test]
    fn shares_priced_on_usdc_sent_dilute_the_holders() {
        let (nav, supply): (u64, u64) = (900_000_000, 900_000_000);
        let (usdc_amount, value_added): (u64, u64) = (100_000_000, 99_009_900);

        // Priced on the value added: the earlier shares keep their 900 USDC.
        let (minted, _) =
            deposit_shares_for_value(usdc_amount, value_added, supply, nav, MINIMUM_SHARES)
                .unwrap();
        assert_eq!(minted, 99_009_900);
        let earlier_shares_value =
            (nav + value_added) as u128 * supply as u128 / (supply + minted) as u128;
        assert_eq!(earlier_shares_value, 900_000_000);

        // Priced on the USDC sent, the program before the fix: the depositor
        // gets 100,000,000 shares and the earlier shares lose 0.8911 USDC.
        let (minted, _) = deposit_shares(usdc_amount, supply, nav).unwrap();
        assert_eq!(minted, 100_000_000);
        let earlier_shares_value =
            (nav + value_added) as u128 * supply as u128 / (supply + minted) as u128;
        assert_eq!(earlier_shares_value, 899_108_910);
    }

    #[test]
    fn valuation_scales_by_decimals_and_exponent() {
        // 1.44 TSLAx at eight decimals, $250 on a Pyth equity feed (exponent -5),
        // is 360 USDC.
        assert_eq!(
            asset_value_in_usdc(144_000_000, 25_000_000, -5, 8, 6).unwrap(),
            360_000_000
        );
        // 3 NVDAx at eight decimals, $180 at exponent -8, is 540 USDC.
        assert_eq!(
            asset_value_in_usdc(300_000_000, 18_000_000_000, -8, 8, 6).unwrap(),
            540_000_000
        );
        // 24 USDC buys 0.096 TSLAx at eight decimals.
        assert_eq!(
            usdc_to_asset_amount(24_000_000, 25_000_000, -5, 8, 6).unwrap(),
            9_600_000
        );
    }

    #[test]
    fn fee_rounds_up_against_the_holders() {
        const SECONDS_PER_YEAR: u64 = 31_536_000;
        // The book's year: 1% of 1,350,000,000 shares is 13,500,000, exactly.
        assert_eq!(
            fee_shares(1_350_000_000, 100, SECONDS_PER_YEAR, SECONDS_PER_YEAR).unwrap(),
            13_500_000
        );
        // One day of 1% on 1,000,000,000 shares is 27,397.26: the manager is
        // minted 27,398.
        assert_eq!(
            fee_shares(1_000_000_000, 100, 86_400, SECONDS_PER_YEAR).unwrap(),
            27_398
        );
        // A fee owed at all is at least one share, however short the period.
        assert_eq!(
            fee_shares(1_000_000_000, 100, 1, SECONDS_PER_YEAR).unwrap(),
            1
        );
        // No supply, no fee.
        assert_eq!(
            fee_shares(0, 100, SECONDS_PER_YEAR, SECONDS_PER_YEAR).unwrap(),
            0
        );
    }

    #[test]
    fn sell_floor_rounds_up() {
        // The program's test: 11,999,999 NVDAx minor units at $200.00000001
        // are worth 23,999,998.0012 USDC minor units, 99% of which is
        // 23,759,998.001188. Rounded up in one division the floor is
        // 23,759,999; flooring the value and then the share gave 23,759,998.
        let floor =
            asset_value_share_in_usdc_rounded_up(11_999_999, 20_000_000_001, -8, 8, 6, 9_900)
                .unwrap();
        assert_eq!(floor, 23_759_999);
        let value = asset_value_in_usdc(11_999_999, 20_000_000_001, -8, 8, 6).unwrap();
        assert_eq!(mul_div_floor(value, 9_900, 10_000).unwrap(), 23_759_998);
        // A whole figure is unchanged: 0.12 NVDAx at $200 is 24 USDC, 99% of
        // which is 23.76 USDC exactly.
        assert_eq!(
            asset_value_share_in_usdc_rounded_up(12_000_000, 20_000_000_000, -8, 8, 6, 9_900)
                .unwrap(),
            23_760_000
        );
    }

    #[test]
    fn rebalance_trades_the_smaller_gap() {
        // The book's rebalance: NVDAx $24 over its $576 target, TSLAx $24 under.
        assert_eq!(rebalance_trade_value(600, 576, 360, 384), Some(24));
        // A fund at target has nothing to trade.
        assert_eq!(rebalance_trade_value(576, 576, 384, 384), None);
    }

    #[test]
    fn round_trip_not_profitable() {
        let (minted, _) = deposit_shares(100, 200, 150).unwrap();
        let back =
            mul_div_floor((150 + 100) as u128, minted as u128, (200 + minted) as u128).unwrap();
        assert!(back <= 100);
    }
}
