use anchor_lang::prelude::*;
use anchor_spl::token_interface::{Mint, TokenAccount, TokenInterface};

use crate::constants::{
    BASIS_POINTS_DENOMINATOR, MARKET_SEED, QUOTE_VAULT_SEED, UNDERLYING_VAULT_SEED,
};
use crate::errors::OptionsError;
use crate::state::Market;
use crate::transfer_fee::require_no_transfer_fee;

pub fn handle_initialize_market(
    context: Context<InitializeMarketAccountConstraints>,
    market_id: u64,
    fee_bps: u16,
) -> Result<()> {
    // Anyone can create a market. The signer becomes its admin, who collects
    // the fees, and chooses the fee taken from every premium. The market's
    // address includes the admin's address and `market_id`, so nobody can
    // create a market at an address another wallet would get, and a pair of
    // tokens can have many markets. Writers and buyers choose which market
    // to trade on by its address.

    // The market records the amounts sent to its vaults, so a token that
    // keeps a fee from every transfer cannot be either of its two tokens.
    require_no_transfer_fee(&context.accounts.underlying_mint.to_account_info())?;
    require_no_transfer_fee(&context.accounts.quote_mint.to_account_info())?;

    // Options on a token settled in the same token are meaningless.
    require_keys_neq!(
        context.accounts.underlying_mint.key(),
        context.accounts.quote_mint.key(),
        OptionsError::InvalidParameter
    );
    // A fee of 100% or more would leave the writer nothing from a sale. Zero
    // is allowed: a venue run at cost is a valid choice.
    require!(
        fee_bps < BASIS_POINTS_DENOMINATOR as u16,
        OptionsError::InvalidParameter
    );

    let market = &mut context.accounts.market;
    market.admin = context.accounts.admin.key();
    market.market_id = market_id;
    market.underlying_mint = context.accounts.underlying_mint.key();
    market.quote_mint = context.accounts.quote_mint.key();
    market.underlying_vault = context.accounts.underlying_vault.key();
    market.quote_vault = context.accounts.quote_vault.key();
    market.underlying_owed = 0;
    market.quote_owed = 0;
    market.fees_owed = 0;
    market.fee_bps = fee_bps;
    market.bump = context.bumps.market;

    Ok(())
}

#[derive(Accounts)]
// The leading underscore is for rustc: `#[derive(Accounts)]` expands
// `_market_id` into a path that never reads it, so the plain name warns as
// unused. The `seeds` expression below is the real use.
#[instruction(_market_id: u64)]
pub struct InitializeMarketAccountConstraints<'info> {
    /// Pays the rent and becomes the market's admin. Any wallet can be one.
    #[account(mut)]
    pub admin: Signer<'info>,

    // One venue per pair of tokens, admin and `market_id`. Every option
    // written on this venue shares its two vaults and its one fee.
    #[account(
        init,
        payer = admin,
        space = Market::DISCRIMINATOR.len() + Market::INIT_SPACE,
        seeds = [MARKET_SEED, underlying_mint.key().as_ref(), quote_mint.key().as_ref(), admin.key().as_ref(), _market_id.to_le_bytes().as_ref()],
        bump,
    )]
    pub market: Box<Account<'info, Market>>,

    pub underlying_mint: Box<InterfaceAccount<'info, Mint>>,

    pub quote_mint: Box<InterfaceAccount<'info, Mint>>,

    // The market account is the token authority of both vaults: it signs
    // every transfer out of them with its own PDA seeds.
    #[account(
        init,
        payer = admin,
        seeds = [UNDERLYING_VAULT_SEED, market.key().as_ref()],
        bump,
        token::mint = underlying_mint,
        token::authority = market,
        token::token_program = token_program,
    )]
    pub underlying_vault: Box<InterfaceAccount<'info, TokenAccount>>,

    #[account(
        init,
        payer = admin,
        seeds = [QUOTE_VAULT_SEED, market.key().as_ref()],
        bump,
        token::mint = quote_mint,
        token::authority = market,
        token::token_program = token_program,
    )]
    pub quote_vault: Box<InterfaceAccount<'info, TokenAccount>>,

    pub token_program: Interface<'info, TokenInterface>,
    pub system_program: Program<'info, System>,
}
