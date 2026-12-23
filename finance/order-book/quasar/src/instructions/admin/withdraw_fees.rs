use quasar_lang::prelude::*;
use quasar_spl::prelude::*;

use crate::errors::OrderBookError;
use crate::state::Market;
use crate::token_calls::transfer_checked;

/// Drain the market's accumulated taker fees into the authority's token
/// account. Authority-only - arbitrary callers must not be able to siphon the
/// fee vault. Transfers the current balance of the fee vault in full.
#[derive(Accounts)]
pub struct WithdrawFeesAccountConstraints {
    #[account(has_one(fee_vault @ OrderBookError::InvalidFeeVault))]
    pub market: Account<Market>,

    #[account(mut)]
    pub fee_vault: InterfaceAccount<TokenAccount>,

    #[account(mut)]
    pub authority_quote_account: InterfaceAccount<TokenAccount>,

    pub quote_mint: InterfaceAccount<Mint>,

    pub authority: Signer,

    pub token_program: Program<Token>,
}

#[inline(always)]
pub fn handle_withdraw_fees(accounts: &mut WithdrawFeesAccountConstraints) -> Result<()> {
    require!(
        accounts.authority.address() == accounts.market.authority(),
        OrderBookError::NotMarketAuthority
    );

    let fee_balance = accounts.fee_vault.amount();
    if fee_balance == 0 {
        // Nothing to do - exit quietly rather than failing, so this
        // instruction is safe to call on a cron/heartbeat even when there
        // haven't been any fills since the last run.
        return Ok(());
    }

    let base_mint = *accounts.market.base_mint();
    let quote_mint = *accounts.market.quote_mint();
    let creator = *accounts.market.authority();
    let market_id = accounts.market.market_id();
    let seeds = Market::seeds(&base_mint, &quote_mint, &creator, &market_id)
        .with_bump(accounts.market.bump());
    let decimals = accounts.quote_mint.decimals();

    transfer_checked(
        &accounts.token_program,
        &mut accounts.fee_vault,
        &accounts.quote_mint,
        &mut accounts.authority_quote_account,
        &accounts.market,
        fee_balance,
        decimals,
    )
    .invoke_signed(&seeds)?;

    Ok(())
}
