use anchor_lang::prelude::*;
use anchor_lang::solana_program::bpf_loader_upgradeable;
use anchor_spl::{
    associated_token::AssociatedToken,
    token_interface::{Mint, TokenAccount, TokenInterface},
};

use crate::constants::{BASE_VAULT_SEED, BASIS_POINTS_DENOMINATOR, MARKET_SEED, QUOTE_VAULT_SEED};
use crate::errors::PropAmmError;
use crate::state::Market;

/// Quote parameters set at market creation. Bundled into one struct so the
/// instruction signature stays readable.
#[derive(AnchorSerialize, AnchorDeserialize, Clone)]
pub struct MarketParameters {
    /// Decimal places the oracle quotes its price in (e.g. 8).
    pub oracle_scale: u32,

    /// Half-spread in basis points: ask = oracle + spread, bid = oracle - spread.
    pub spread_bps: u16,

    /// Maximum oracle confidence band tolerated, in basis points of the price.
    pub max_confidence_bps: u16,
}

pub fn handle_initialize_market(
    context: Context<InitializeMarketAccountConstraints>,
    parameters: MarketParameters,
) -> Result<()> {
    // Only the wallet that can upgrade the program may create a market. There
    // is one market per token pair and its creator becomes the operator, who
    // sets the spread, picks the oracle feed and owns the inventory. That
    // wallet already controls the program's code, so this trusts nobody new.
    // Without this check the first wallet to call would become the operator
    // for the pair and choose its parameters.
    require!(
        context.accounts.program_data.upgrade_authority_address
            == Some(context.accounts.operator.key()),
        PropAmmError::NotUpgradeAuthority
    );

    let denominator = BASIS_POINTS_DENOMINATOR as u16;
    // A market quoting the same token against itself prices nothing.
    require_keys_neq!(
        context.accounts.base_mint.key(),
        context.accounts.quote_mint.key(),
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
    market.operator = context.accounts.operator.key();
    market.base_mint = context.accounts.base_mint.key();
    market.quote_mint = context.accounts.quote_mint.key();
    market.oracle_feed = context.accounts.oracle_feed.key();
    market.price_feed_program = *context.accounts.oracle_feed.owner;
    market.base_vault = context.accounts.base_vault.key();
    market.quote_vault = context.accounts.quote_vault.key();
    market.oracle_scale = parameters.oracle_scale;
    market.base_decimals = context.accounts.base_mint.decimals;
    market.quote_decimals = context.accounts.quote_mint.decimals;
    market.spread_bps = parameters.spread_bps;
    market.max_confidence_bps = parameters.max_confidence_bps;
    market.paused = false;
    market.bump = context.bumps.market;

    Ok(())
}

#[derive(Accounts)]
pub struct InitializeMarketAccountConstraints<'info> {
    /// Pays the rent, becomes the market's operator, and must be the
    /// program's upgrade authority.
    #[account(mut)]
    pub operator: Signer<'info>,

    /// This program's `ProgramData` account, which the loader keeps at the
    /// address derived from the program's address. It stores the program's
    /// upgrade authority.
    #[account(
        seeds = [crate::ID.as_ref()],
        bump,
        seeds::program = bpf_loader_upgradeable::ID,
    )]
    pub program_data: Box<Account<'info, ProgramData>>,

    // One market per pair: the deployment IS the firm. A real prop AMM is a
    // closed program deployed by the market-making firm itself, so there is no
    // reason for two markets in the same pair to coexist in one deployment.
    #[account(
        init,
        payer = operator,
        space = Market::DISCRIMINATOR.len() + Market::INIT_SPACE,
        seeds = [MARKET_SEED, base_mint.key().as_ref(), quote_mint.key().as_ref()],
        bump,
    )]
    pub market: Box<Account<'info, Market>>,

    pub base_mint: Box<InterfaceAccount<'info, Mint>>,

    pub quote_mint: Box<InterfaceAccount<'info, Mint>>,

    /// CHECK: The oracle feed account. Its key and its owning program are
    /// stored on the market, and every read requires that owner and validates
    /// the layout, scale, and freshness; it is never trusted by type. Swap for
    /// a real Pyth price feed in production.
    pub oracle_feed: UncheckedAccount<'info>,

    // The market account itself is the token authority of both vaults and
    // signs their outgoing transfers with its own seeds, so no separate
    // signing account is needed.
    #[account(
        init,
        payer = operator,
        seeds = [BASE_VAULT_SEED, market.key().as_ref()],
        bump,
        token::mint = base_mint,
        token::authority = market,
        token::token_program = token_program,
    )]
    pub base_vault: Box<InterfaceAccount<'info, TokenAccount>>,

    #[account(
        init,
        payer = operator,
        seeds = [QUOTE_VAULT_SEED, market.key().as_ref()],
        bump,
        token::mint = quote_mint,
        token::authority = market,
        token::token_program = token_program,
    )]
    pub quote_vault: Box<InterfaceAccount<'info, TokenAccount>>,

    pub token_program: Interface<'info, TokenInterface>,
    pub associated_token_program: Program<'info, AssociatedToken>,
    pub system_program: Program<'info, System>,
}
