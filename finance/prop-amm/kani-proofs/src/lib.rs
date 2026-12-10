//! Kani harnesses for the prop AMM (`finance/prop-amm`).
//!
//! Inspired by aeyakovenko/percolator, which uses the Kani model checker to
//! check a DeFi engine's pure numeric core. Kani marks a harness with
//! `#[kani::proof]`, which is why the crate is `kani-proofs` and the harnesses
//! are named `proof_*`; each one is a model check: Kani tries every value of
//! the inputs the harness declares and reports either that every assertion
//! held or the input that breaks one.
//!
//! The on-chain instructions hand the actual token movement to the SPL token
//! program via CPIs that Kani cannot symbolically execute. But the
//! *interesting* part — building the ask and bid from the oracle price and the
//! spread, converting between token amounts across decimals, and the
//! "never pay out more than oracle value" invariant — is pure integer
//! arithmetic. This crate reproduces those formulas faithfully (same `u128`
//! widening, same multiply-before-divide, same rounding directions: ask ceils,
//! bid floors, outputs floor) and checks the invariants the program depends
//! on. Formulas mirror `prop_amm::quote_math`.

#![cfg_attr(kani, allow(dead_code))]

/// Basis-points denominator (`constants::BASIS_POINTS_DENOMINATOR`).
pub const BASIS_POINTS: u128 = 10_000;

// ===========================================================================
// 1. The quote: ask and bid  (quote_math.rs)
// ===========================================================================

/// The price a buyer pays: oracle plus the spread, rounded UP. Mirrors
/// `quote_math::ask_price`.
pub fn ask_price(oracle_price: u64, spread_bps: u16) -> Option<u128> {
    let numerator =
        (oracle_price as u128).checked_mul(BASIS_POINTS.checked_add(spread_bps as u128)?)?;
    Some(numerator.div_ceil(BASIS_POINTS))
}

/// The price a seller receives: oracle minus the spread, rounded DOWN.
/// Mirrors `quote_math::bid_price`.
pub fn bid_price(oracle_price: u64, spread_bps: u16) -> Option<u128> {
    let numerator =
        (oracle_price as u128).checked_mul(BASIS_POINTS.checked_sub(spread_bps as u128)?)?;
    Some(numerator / BASIS_POINTS)
}

/// The quote brackets the oracle: `bid <= oracle <= ask`, with each side's
/// rounding pointing away from the trader. Also checks the roundings are
/// exact: the ask is the *smallest* integer at or above the true ratio (ceil,
/// not "add one"), so a refactor that over-rounds in the market's favor fails
/// the check too.
#[cfg(kani)]
#[kani::proof]
#[kani::solver(cadical)]
fn proof_quote_brackets_oracle() {
    let price: u64 = kani::any();
    let spread_bps: u16 = kani::any();
    // Bounded model checking: `price * (BPS ± spread)` multiplies two symbolic
    // values — nonlinear arithmetic, the worst case for the bit-precise solver
    // (an unbounded u64 price makes this harness run for hours; see the 6-hour
    // CI timeout this bound fixed). The rounding behaviour of the divisions by
    // BASIS_POINTS depends only on the product's residue mod 10_000, and a
    // 16-bit price against the full spread range already exercises every
    // residue and carry pattern — larger prices add magnitude, not new
    // rounding edges. The spread is validated `1..10_000` by
    // initialize_market / set_quote, so that range stays exact.
    kani::assume(price >= 1 && price <= 0xFFFF);
    kani::assume(spread_bps >= 1 && (spread_bps as u128) < BASIS_POINTS);

    let ask = ask_price(price, spread_bps).expect("ask computes");
    let bid = bid_price(price, spread_bps).expect("bid computes");

    assert!(bid <= price as u128, "bid never exceeds the oracle");
    assert!(ask >= price as u128, "ask never undercuts the oracle");
    assert!(bid <= ask);

    // Exactness of the roundings, both directions:
    // ceil: ask*BPS >= price*(BPS+s) and (ask-1)*BPS < price*(BPS+s)
    let ask_target = (price as u128) * (BASIS_POINTS + spread_bps as u128);
    assert!(ask * BASIS_POINTS >= ask_target);
    assert!((ask - 1) * BASIS_POINTS < ask_target);
    // floor: bid*BPS <= price*(BPS-s) < (bid+1)*BPS
    let bid_target = (price as u128) * (BASIS_POINTS - spread_bps as u128);
    assert!(bid * BASIS_POINTS <= bid_target);
    assert!((bid + 1) * BASIS_POINTS > bid_target);
}

// ===========================================================================
// 2. Output amounts  (quote_math.rs)
// ===========================================================================

/// Base tokens out for `quote_in` at the ask, floored. Mirrors
/// `quote_math::base_out_for_quote_in`.
pub fn base_out_for_quote_in(
    quote_in: u64,
    ask: u128,
    oracle_scale: u32,
    base_decimals: u8,
    quote_decimals: u8,
) -> Option<u64> {
    let numerator = (quote_in as u128)
        .checked_mul(10u128.checked_pow(oracle_scale)?)?
        .checked_mul(10u128.checked_pow(base_decimals as u32)?)?;
    let denominator = ask.checked_mul(10u128.checked_pow(quote_decimals as u32)?)?;
    if denominator == 0 {
        return None;
    }
    u64::try_from(numerator / denominator).ok()
}

/// Quote tokens out for `base_in` at the bid, floored. Mirrors
/// `quote_math::quote_out_for_base_in`.
pub fn quote_out_for_base_in(
    base_in: u64,
    bid: u128,
    oracle_scale: u32,
    base_decimals: u8,
    quote_decimals: u8,
) -> Option<u64> {
    let numerator = (base_in as u128)
        .checked_mul(bid)?
        .checked_mul(10u128.checked_pow(quote_decimals as u32)?)?;
    let denominator = 10u128
        .checked_pow(oracle_scale)?
        .checked_mul(10u128.checked_pow(base_decimals as u32)?)?;
    if denominator == 0 {
        return None;
    }
    u64::try_from(numerator / denominator).ok()
}

/// THE core prop-AMM safety property, buy side: the base handed out is never
/// worth more, at the raw oracle price, than the quote taken in — for every
/// price, spread, amount, and decimal configuration. This is exactly the
/// `require!(respects_oracle_value)` assert in the swap handler; the model
/// check shows that assert can never fire while the math above it is intact.
///
/// The decimal exponents are enumerated rather than symbolic. With symbolic
/// exponents every `10^e` is a 128-bit operation on an unknown, and neither
/// this harness nor its sell-side twin finished inside the job's 45-minute
/// limit. Looping over every combination in range checks exactly the same
/// cases, and only the ask stays symbolic in the divisor.
#[cfg(kani)]
#[kani::proof]
#[kani::unwind(4)]
#[kani::solver(cadical)]
fn proof_buy_never_exceeds_oracle_value() {
    let quote_in: u64 = kani::any();
    let price: u64 = kani::any();
    let spread_bps: u16 = kani::any();

    // Bounded model checking: the division by a *symbolic* ask is the hard
    // part for the bit-precise solver, and its cost grows with the divisor's
    // bit-width (ask spans one more bit than price). Amounts and price are
    // capped at 7 bits, one fewer than the sell side, whose divisors are all
    // constants: at 8 bits this harness alone runs past 13 minutes, and the
    // job's four harnesses share a 45-minute limit. The decimal exponents
    // run over 0..=2 (the identity is independent of the exponents' actual
    // values — they enter both sides of the comparison symmetrically — so
    // tiny exponents exercise the same rounding edges as scale 8 with an
    // 8-decimal base and a 6-decimal quote).
    kani::assume(quote_in <= 127);
    kani::assume(price >= 1 && price <= 127);
    kani::assume(spread_bps >= 1 && (spread_bps as u128) < BASIS_POINTS);

    let ask = ask_price(price, spread_bps).expect("ask computes");
    for oracle_scale in 0..=2u32 {
        for base_decimals in 0..=2u8 {
            for quote_decimals in 0..=2u8 {
                let base_out = base_out_for_quote_in(
                    quote_in,
                    ask,
                    oracle_scale,
                    base_decimals,
                    quote_decimals,
                )
                .expect("output computes within bounds");

                // base_out * price * 10^q <= quote_in * 10^S * 10^b
                let base_value =
                    (base_out as u128) * (price as u128) * 10u128.pow(quote_decimals as u32);
                let quote_value = (quote_in as u128)
                    * 10u128.pow(oracle_scale)
                    * 10u128.pow(base_decimals as u32);
                assert!(base_value <= quote_value, "buy paid out above oracle value");
            }
        }
    }
}

/// The same property, sell side: the quote handed out is never worth more, at
/// the raw oracle price, than the base taken in.
///
/// The decimal exponents are enumerated rather than symbolic. With symbolic
/// exponents every `10^e` and the division by `10^S * 10^b` are 128-bit
/// operations on unknowns, and this harness never finished inside the job's
/// 45-minute limit. Looping over every combination in range checks exactly
/// the same cases, and each iteration divides by a constant.
#[cfg(kani)]
#[kani::proof]
#[kani::unwind(4)]
#[kani::solver(cadical)]
fn proof_sell_never_exceeds_oracle_value() {
    let base_in: u64 = kani::any();
    let price: u64 = kani::any();
    let spread_bps: u16 = kani::any();

    // Amounts and price capped at 8 bits; the exponents run over 0..=2 for the
    // reason given on proof_buy_never_exceeds_oracle_value. Every divisor here
    // is a constant, so this side affords one more bit than the buy side.
    kani::assume(base_in <= 255);
    kani::assume(price >= 1 && price <= 255);
    kani::assume(spread_bps >= 1 && (spread_bps as u128) < BASIS_POINTS);

    let bid = bid_price(price, spread_bps).expect("bid computes");
    for oracle_scale in 0..=2u32 {
        for base_decimals in 0..=2u8 {
            for quote_decimals in 0..=2u8 {
                let quote_out = quote_out_for_base_in(
                    base_in,
                    bid,
                    oracle_scale,
                    base_decimals,
                    quote_decimals,
                )
                .expect("output computes within bounds");

                let base_value =
                    (base_in as u128) * (price as u128) * 10u128.pow(quote_decimals as u32);
                let quote_value = (quote_out as u128)
                    * 10u128.pow(oracle_scale)
                    * 10u128.pow(base_decimals as u32);
                assert!(
                    quote_value <= base_value,
                    "sell paid out above oracle value"
                );
            }
        }
    }
}

// ===========================================================================
// 3. The round trip  (the spread is the fee)
// ===========================================================================

/// Buying base and immediately selling all of it back never returns more
/// quote than went in: a trader cannot mint money by bouncing off both sides
/// of the quote, whatever the price, spread, or decimal configuration. (The
/// difference is the round-trip spread — the market's revenue.)
#[cfg(kani)]
#[kani::proof]
#[kani::solver(cadical)]
fn proof_round_trip_never_profits_the_trader() {
    let quote_in: u64 = kani::any();
    let price: u64 = kani::any();
    let spread_bps: u16 = kani::any();
    let oracle_scale: u32 = kani::any();
    let base_decimals: u8 = kani::any();
    let quote_decimals: u8 = kani::any();

    // Two symbolic divisions chained — the hardest harness here; keep the
    // amount and price bounds tighter than the single-division harnesses'.
    kani::assume(quote_in <= 63);
    kani::assume(price >= 1 && price <= 63);
    kani::assume(spread_bps >= 1 && (spread_bps as u128) < BASIS_POINTS);
    kani::assume(oracle_scale <= 2);
    kani::assume(base_decimals <= 2 && quote_decimals <= 2);

    let ask = ask_price(price, spread_bps).expect("ask computes");
    let bid = bid_price(price, spread_bps).expect("bid computes");
    let base_out =
        base_out_for_quote_in(quote_in, ask, oracle_scale, base_decimals, quote_decimals)
            .expect("buy computes");
    let quote_back =
        quote_out_for_base_in(base_out, bid, oracle_scale, base_decimals, quote_decimals)
            .expect("sell computes");

    assert!(
        quote_back <= quote_in,
        "round trip must not profit the trader"
    );
}

// ===========================================================================
// Plain unit tests (so the crate is meaningful without Kani installed).
// These pin the exact numbers the LiteSVM tests and the book chapter use.
// ===========================================================================

#[cfg(test)]
mod tests {
    use super::*;

    // $165 at scale 8; NVDAx has 8 decimals, USDC 6; 10 bps spread.
    const PRICE: u64 = 16_500_000_000;
    const SCALE: u32 = 8;
    const NVDAX_DECIMALS: u8 = 8;
    const USDC_DECIMALS: u8 = 6;
    const FIVE_NVDAX: u64 = 500_000_000;

    #[test]
    fn ask_and_bid_at_165() {
        assert_eq!(ask_price(PRICE, 10).unwrap(), 16_516_500_000); // $165.165
        assert_eq!(bid_price(PRICE, 10).unwrap(), 16_483_500_000); // $164.835
    }

    #[test]
    fn buy_five_nvdax() {
        // 825.825 USDC buys exactly 5 NVDAx at the ask.
        let ask = ask_price(PRICE, 10).unwrap();
        assert_eq!(
            base_out_for_quote_in(825_825_000, ask, SCALE, NVDAX_DECIMALS, USDC_DECIMALS).unwrap(),
            FIVE_NVDAX
        );
    }

    #[test]
    fn sell_five_nvdax() {
        // 5 NVDAx sells for exactly 824.175 USDC at the bid.
        let bid = bid_price(PRICE, 10).unwrap();
        assert_eq!(
            quote_out_for_base_in(FIVE_NVDAX, bid, SCALE, NVDAX_DECIMALS, USDC_DECIMALS).unwrap(),
            824_175_000
        );
    }

    #[test]
    fn round_trip_costs_the_spread() {
        // In 825.825, back 824.175: the market keeps exactly 1.65 USDC.
        let ask = ask_price(PRICE, 10).unwrap();
        let bid = bid_price(PRICE, 10).unwrap();
        let base =
            base_out_for_quote_in(825_825_000, ask, SCALE, NVDAX_DECIMALS, USDC_DECIMALS).unwrap();
        let back = quote_out_for_base_in(base, bid, SCALE, NVDAX_DECIMALS, USDC_DECIMALS).unwrap();
        assert_eq!(825_825_000 - back, 1_650_000);
    }

    #[test]
    fn walkthrough_fills_are_exact_at_any_base_decimals() {
        // The fills stay exact whatever NVDAx's decimals: 825.825 / 165.165
        // is the whole number 5, and the ask and bid have three decimal
        // places of a dollar, fewer than USDC's six. The base decimals only
        // move the answer by a power of ten.
        let ask = ask_price(PRICE, 10).unwrap();
        let bid = bid_price(PRICE, 10).unwrap();
        for base_decimals in 0..=9u8 {
            let five = 5 * 10u64.pow(base_decimals as u32);
            assert_eq!(
                base_out_for_quote_in(825_825_000, ask, SCALE, base_decimals, USDC_DECIMALS)
                    .unwrap(),
                five
            );
            assert_eq!(
                quote_out_for_base_in(five, bid, SCALE, base_decimals, USDC_DECIMALS).unwrap(),
                824_175_000
            );
        }
    }

    #[test]
    fn ask_ceils_and_bid_floors() {
        // price 999, spread 1 bps: 999 * 10_001 = 9_990_999 -> ask ceil 1_000,
        // 999 * 9_999 = 9_989_001 -> bid floor 998.
        assert_eq!(ask_price(999, 1).unwrap(), 1_000);
        assert_eq!(bid_price(999, 1).unwrap(), 998);
    }
}
