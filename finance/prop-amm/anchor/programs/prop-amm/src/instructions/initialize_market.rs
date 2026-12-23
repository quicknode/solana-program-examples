use anchor_lang::prelude::*;
use anchor_spl::token;
use anchor_spl::{
    associated_token::AssociatedToken,
    token_interface::{Mint, TokenAccount, TokenInterface},
};

use crate::constants::{BASE_VAULT_SEED, BASIS_POINTS_DENOMINATOR, MARKET_SEED, QUOTE_VAULT_SEED};
use crate::errors::PropAmmError;
use crate::state::Market;

/// Quote parameters set at market creation. Bundled into one struct so the
/// instruction signature stays readable.
#[derive(Clone, IdlType, wincode::SchemaRead, wincode::SchemaWrite)]
pub struct MarketParameters {
    /// Decimal places the oracle quotes its price in (e.g. 8).
    pub oracle_scale: u32,

    /// Half-spread in basis points: ask = oracle + spread, bid = oracle - spread.
    pub spread_bps: u16,

    /// Maximum oracle confidence band tolerated, in basis points of the price.
    pub max_confidence_bps: u16,
}

pub fn handle_initialize_market(
    context: &mut Context<InitializeMarketAccountConstraints>,
    market_id: u64,
    parameters: MarketParameters,
) -> Result<()> {
    let denominator = BASIS_POINTS_DENOMINATOR as u16;
    // A market quoting the same token against itself prices nothing.
    require_keys_neq!(
        context.accounts.base_mint.address(),
        context.accounts.quote_mint.address(),
        PropAmmError::InvalidParameter
    );
    // Zero spread means quoting the oracle price for free while paying adverse
    // selection on every fill — almost certainly a configuration mistake, so
    // it is rejected rather than allowed to bleed. At or above 100% the bid
    // goes to zero or below and the quote stops meaning anything.
    require!(
        parameters.spread_bps > 0 && parameters.spread_bps < denominator,
        PropAmmError::InvalidParameter
    );
    // Zero would reject every real feed (which always reports some uncertainty);
    // above 100% is meaningless. Anything in between is a valid risk choice.
    require!(
        parameters.max_confidence_bps > 0 && parameters.max_confidence_bps < denominator,
        PropAmmError::InvalidParameter
    );

    let market = &mut context.accounts.market;
    market.operator = *context.accounts.operator.address();
    market.market_id = market_id;
    market.base_mint = *context.accounts.base_mint.address();
    market.quote_mint = *context.accounts.quote_mint.address();
    market.oracle_feed = *context.accounts.oracle_feed.address();
    market.price_feed_program = *context.accounts.oracle_feed.account().owner();
    market.base_vault = *context.accounts.base_vault.address();
    market.quote_vault = *context.accounts.quote_vault.address();
    market.oracle_scale = parameters.oracle_scale;
    market.base_decimals = context.accounts.base_mint.decimals();
    market.quote_decimals = context.accounts.quote_mint.decimals();
    market.spread_bps = parameters.spread_bps;
    market.max_confidence_bps = parameters.max_confidence_bps;
    market.paused = false;
    market.bump = context.bumps.market;

    Ok(())
}

#[derive(Accounts)]
// The leading underscore is for rustc: `#[derive(Accounts)]` expands
// `_market_id` into a path that never reads it, so the plain name warns as
// unused. The `seeds` expression below is the real use.
#[instruction(_market_id: u64)]
pub struct InitializeMarketAccountConstraints {
    /// Pays the rent and becomes the market's operator. Any wallet may call.
    #[account(mut)]
    pub operator: Signer,

    // The address includes the creator and a number the creator picks, so
    // each creator has their own addresses for a pair: Mallory creating a
    // market cannot occupy the address Alice's market will have. The number
    // lets one creator run several markets for the same pair.
    #[account(
        init,
        payer = operator,
        space = Market::DISCRIMINATOR.len() + Market::INIT_SPACE,
        seeds = [
            MARKET_SEED,
            base_mint.address().as_ref(),
            quote_mint.address().as_ref(),
            operator.address().as_ref(),
            _market_id.to_le_bytes(),
        ],
        bump,
    )]
    pub market: BorshAccount<Market>,

    pub base_mint: InterfaceAccount<Mint>,

    pub quote_mint: InterfaceAccount<Mint>,

    /// CHECK: The oracle feed account. Its key and its owning program are
    /// stored on the market, and every read requires that owner and validates
    /// the layout, scale, and freshness; it is never trusted by type. Swap for
    /// a real Pyth price feed in production.
    pub oracle_feed: UncheckedAccount,

    // The market account itself is the token authority of both vaults and
    // signs their outgoing transfers with its own seeds, so no separate
    // signing account is needed.
    #[account(
        init,
        payer = operator,
        seeds = [BASE_VAULT_SEED, market.address().as_ref()],
        bump,
        token::mint = base_mint,
        token::authority = market,
        token::token_program = token_program,
    )]
    pub base_vault: InterfaceAccount<TokenAccount>,

    #[account(
        init,
        payer = operator,
        seeds = [QUOTE_VAULT_SEED, market.address().as_ref()],
        bump,
        token::mint = quote_mint,
        token::authority = market,
        token::token_program = token_program,
    )]
    pub quote_vault: InterfaceAccount<TokenAccount>,

    pub token_program: Interface<TokenInterface>,
    pub associated_token_program: Program<AssociatedToken>,
    pub system_program: Program<System>,
}
