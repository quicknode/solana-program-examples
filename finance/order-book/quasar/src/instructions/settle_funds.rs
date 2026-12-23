use quasar_lang::prelude::*;
use quasar_spl::prelude::*;

use crate::errors::OrderBookError;
use crate::state::{Market, MarketUser, read_stored};
use crate::token_calls::transfer_checked;

#[derive(Accounts)]
pub struct SettleFundsAccountConstraints {
    pub owner: Signer,

    // `has_one` binds these vaults/mints to the addresses stored on the Market
    // PDA. Without them a caller could substitute the fee_vault (same mint +
    // authority as quote_vault) for `quote_vault` and drain accumulated taker
    // fees, since transfer_checked only verifies mint + authority on the
    // source account, not its identity.
    #[account(
        has_one(base_vault @ OrderBookError::InvalidBaseVault),
        has_one(quote_vault @ OrderBookError::InvalidQuoteVault),
        has_one(base_mint @ OrderBookError::InvalidBaseMint),
        has_one(quote_mint @ OrderBookError::InvalidQuoteMint),
    )]
    pub market: Account<Market>,

    #[account(mut, seeds(market, owner, bump = market_user.bump()))]
    pub market_user: Pda<Account<MarketUser>>,

    #[account(mut)]
    pub base_vault: InterfaceAccount<TokenAccount>,
    #[account(mut)]
    pub quote_vault: InterfaceAccount<TokenAccount>,
    #[account(mut)]
    pub user_base_account: InterfaceAccount<TokenAccount>,
    #[account(mut)]
    pub user_quote_account: InterfaceAccount<TokenAccount>,

    pub base_mint: InterfaceAccount<Mint>,
    pub quote_mint: InterfaceAccount<Mint>,

    pub token_program: Program<Token>,
}

#[inline(always)]
pub fn handle_settle_funds(accounts: &mut SettleFundsAccountConstraints) -> Result<()> {
    // Snapshot the amounts owed and zero the counters; the transfers below
    // pay out the snapshot. If a transfer fails, the whole transaction
    // reverts, zeroing included.
    let mut market_user: MarketUser = read_stored(&*accounts.market_user)?;
    let base_amount = market_user.unsettled_base;
    let quote_amount = market_user.unsettled_quote;
    market_user.unsettled_base = 0;
    market_user.unsettled_quote = 0;
    accounts.market_user.set_inner(&market_user)?;

    // Seeds to sign as the market PDA (the authority of both vaults).
    let base_mint = *accounts.market.base_mint();
    let quote_mint = *accounts.market.quote_mint();
    let creator = *accounts.market.authority();
    let market_id = accounts.market.market_id();
    let seeds = Market::seeds(&base_mint, &quote_mint, &creator, &market_id)
        .with_bump(accounts.market.bump());

    if base_amount > 0 {
        let decimals = accounts.base_mint.decimals();
        transfer_checked(
            &accounts.token_program,
            &mut accounts.base_vault,
            &accounts.base_mint,
            &mut accounts.user_base_account,
            &accounts.market,
            base_amount,
            decimals,
        )
        .invoke_signed(&seeds)?;
    }

    if quote_amount > 0 {
        let decimals = accounts.quote_mint.decimals();
        transfer_checked(
            &accounts.token_program,
            &mut accounts.quote_vault,
            &accounts.quote_mint,
            &mut accounts.user_quote_account,
            &accounts.market,
            quote_amount,
            decimals,
        )
        .invoke_signed(&seeds)?;
    }

    Ok(())
}
