use quasar_lang::prelude::*;

/// One quoted market. Mirrors the Anchor `Market` field-for-field; see the
/// Anchor sibling's README for what each field means. `paused` is a `u8`
/// (0 = quoting, 1 = pulled) because the account layout is zero-copy.
///
/// Note what this account does NOT hold, compared to a curve AMM's pool: no
/// liquidity-provider mint, no fee ledger, no reserves that pricing depends
/// on. The operator is the only capital in the market.
///
/// Anyone may create a market. Its address is derived from the two tokens,
/// the creator's address and a number the creator picks (`market_id`), so
/// each creator has their own addresses for a pair and nobody can occupy an
/// address someone else expects. The creator is recorded as `operator` and
/// never changes.
///
/// The market account is also the token authority of both vaults: it signs
/// their outgoing transfers with its own seeds, so `bump` is stored to avoid
/// re-deriving it on every CPI.
#[account(discriminator = 100)]
#[seeds(
    b"market",
    base_mint: Address,
    quote_mint: Address,
    operator: Address,
    market_id: u64
)]
pub struct Market {
    /// The wallet that created the market. A seed of the market's address.
    pub operator: Address,
    /// The number the operator picked at creation. A seed of the market's
    /// address, so one operator can run several markets for the same pair.
    pub market_id: u64,
    pub base_mint: Address,
    pub quote_mint: Address,
    pub oracle_feed: Address,
    /// The program that owned `oracle_feed` when the market was created. Every
    /// price read requires the feed account to still be owned by it, so an
    /// account at that address written by any other program is refused as a
    /// price.
    pub price_feed_program: Address,
    pub base_vault: Address,
    pub quote_vault: Address,
    /// Decimal places the oracle price is quoted in, pinned at creation.
    pub oracle_scale: u32,
    pub base_decimals: u8,
    pub quote_decimals: u8,
    /// Half-spread in basis points: ask = oracle + spread, bid = oracle - spread.
    /// The spread is the operator's entire revenue — there is no separate fee.
    pub spread_bps: u16,
    /// Maximum oracle confidence band, in basis points of the price, the
    /// market will quote against.
    pub max_confidence_bps: u16,
    /// 1 while the operator has pulled its quotes; swaps are rejected.
    pub paused: u8,
    pub bump: u8,
}
