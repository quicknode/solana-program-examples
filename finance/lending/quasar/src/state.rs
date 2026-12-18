//! Program accounts. Quasar accounts are zero-copy; fixed-size fields only
//! (no `Vec`), which is why this Quasar port models an isolated single-collateral,
//! single-borrow position per obligation rather than the Anchor version's
//! multi-asset obligation.

use quasar_lang::{
    account::Kind,
    prelude::*,
    zeropod::{self, Layout},
};

/// Top-level market config. PDA: `["lending_market", market_id]`.
/// Seeded by its `market_id` index alone — the market is not identified by any
/// individual. `owner` is a stored field used only for authorization. Distinct
/// ids (0, 1, 2 …) give independent, risk-isolated markets.
#[account(discriminator = 1)]
#[seeds(b"lending_market", market_id: u64)]
pub struct LendingMarket {
    pub owner: Address,
    pub market_id: u64,
    pub quote_mint: Address,
    pub bump: u8,
}

/// One asset's pool. PDA: `["reserve", lending_market, liquidity_mint]`.
/// The reserve PDA is the authority of both `liquidity_vault` and `share_mint`.
#[account(discriminator = 2)]
#[seeds(b"reserve", lending_market: Address, liquidity_mint: Address)]
pub struct Reserve {
    pub lending_market: Address,
    pub liquidity_mint: Address,
    pub liquidity_vault: Address,
    pub share_mint: Address,
    pub price_feed: Address,
    pub available_liquidity: u64,
    pub share_mint_supply: u64,
    /// Liquidity owed to the market owner: the program's cut of accrued
    /// interest, carved out of total liquidity and withdrawn via
    /// `collect_program_fees`.
    pub accumulated_program_fees: u64,
    pub borrowed_principal: u128,
    pub borrow_accumulation_factor: u128,
    /// The slot of the last accrual. Every handler that reads the reserve's
    /// value accrues it inline first, so this records when that last ran. It
    /// is not the accrual clock.
    pub last_update_slot: u64,
    /// The Clock's `unix_timestamp` at the last accrual. Interest accrues for
    /// the seconds since, so it follows wall-clock time whatever the slot
    /// length is.
    pub last_accrual_timestamp: i64,
    pub liquidity_decimals: u8,
    pub loan_to_value_bps: u16,
    pub liquidation_threshold_bps: u16,
    pub liquidation_bonus_bps: u16,
    pub close_factor_bps: u16,
    /// Share of accrued borrow interest kept by the program (how the owner earns).
    pub reserve_factor_bps: u16,
    pub optimal_utilization_bps: u16,
    pub min_borrow_rate_bps: u16,
    pub optimal_borrow_rate_bps: u16,
    pub max_borrow_rate_bps: u16,
    /// Widest confidence band, as a fraction of the price, this reserve's
    /// price feed may report and still be valued against. A wider band is
    /// refused (`OracleConfidenceTooWide`), so no borrow, withdrawal or
    /// liquidation is priced off a quote the oracle itself is unsure of.
    pub max_confidence_bps: u16,
    pub bump: u8,
}

/// A borrower's isolated position. PDA: `["obligation", lending_market, owner]`.
/// `collateral_reserve` / `borrow_reserve` are the zero address until first used.
#[account(discriminator = 3)]
#[seeds(b"obligation", lending_market: Address, owner: Address)]
pub struct Obligation {
    pub lending_market: Address,
    pub owner: Address,
    pub collateral_reserve: Address,
    pub deposited_shares: u64,
    pub borrow_reserve: Address,
    pub borrowed_principal: u128,
    pub bump: u8,
}

/// Oracle-shaped price feed: a mantissa, an exponent and a confidence band
/// like Pyth's. PDA: `["price_feed", market, mint]` — scoped to a market (not
/// to any individual); only the market's `owner` may write it, so prices
/// can't be squatted and each market prices its own assets.
/// `price = price_mantissa * 10^exponent`; freshness is checked in slots. In
/// production this account would be a Pyth `PriceUpdateV2`, mapped as
/// `price_mantissa = price_message.price`, `exponent = price_message.exponent`,
/// `confidence = price_message.conf` and `last_updated_slot = posted_slot`,
/// after checking the update's `feed_id`.
#[account(discriminator = 4)]
#[seeds(b"price_feed", market: Address, mint: Address)]
pub struct PriceFeed {
    pub market: Address,
    pub mint: Address,
    pub price_mantissa: i128,
    pub exponent: i32,
    /// How far the publisher's price sources disagree, as half the width of
    /// the interval around `price_mantissa`, in the mantissa's units (Pyth's
    /// `conf`). A reserve refuses a price whose band is wider than its
    /// `max_confidence_bps` of the price, so a market that has stopped
    /// trading, or whose sources disagree, cannot be valued against.
    pub confidence: u64,
    pub last_updated_slot: u64,
    pub bump: u8,
}

/// PDA marker for a reserve's liquidity vault: `["liquidity_vault", reserve]`.
#[derive(Seeds)]
#[seeds(b"liquidity_vault", reserve: Address)]
pub struct LiquidityVaultPda;

/// PDA marker for a reserve's share mint: `["share_mint", reserve]`.
#[derive(Seeds)]
#[seeds(b"share_mint", reserve: Address)]
pub struct ShareMintPda;

/// PDA marker for an obligation's collateral vault: `["obligation_vault", reserve, obligation]`.
#[derive(Seeds)]
#[seeds(b"obligation_vault", reserve: Address, obligation: Address)]
pub struct ObligationVaultPda;

impl LendingMarket {
    /// The market's stored `owner` field. On a wrapper, `.owner()` is the
    /// program that owns the account, so read the field through the view.
    pub fn owner_of(view: &<LendingMarket as Layout>::View) -> &Address {
        view.owner()
    }
}

impl Obligation {
    /// The obligation's stored `owner` field. On a wrapper, `.owner()` is the
    /// program that owns the account, so read the field through the view.
    pub fn owner_of(view: &<Obligation as Layout>::View) -> &Address {
        view.owner()
    }
}

/// A copy of the whole `K` a loaded account holds, for a handler to edit and
/// write back with `set_inner`. The wrapper has already checked the owner and
/// the discriminator; the data after the discriminator is exactly one `K`.
pub fn snapshot<K: Kind>(account: &impl Wrapper) -> Result<K> {
    let body = &account.data()[K::DISCRIMINATOR.len()..];
    zeropod::from_slice(body).map_err(|_| ProgramError::InvalidAccountData)
}
