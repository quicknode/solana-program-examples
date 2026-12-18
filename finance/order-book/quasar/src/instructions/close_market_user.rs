use quasar_lang::prelude::*;

use crate::errors::OrderBookError;
use crate::state::{Market, MarketUser};

/// Close a user's `MarketUser` account for a market and return its rent to
/// the owner who paid it. The account may close only when it holds nothing
/// the program would still need to find: `open_orders_len` must be zero
/// (every resting order cancelled or filled, so no fill or cancel will try
/// to credit it) and both unsettled balances must be zero (everything owed
/// has been paid out by `settle_funds`, so no credit is lost with the
/// account). Anything else is refused with `MarketUserNotClosable`. The
/// owner can call `initialize_market_user` again later to trade on the
/// market afresh.
#[derive(Accounts)]
pub struct CloseMarketUserAccountConstraints {
    pub market: Account<Market>,

    // Checked as the PDA of `market` and the owner the account records, not
    // the signer, so that a signer who is not that owner reaches the
    // handler's `Unauthorized` check instead of failing the seeds check.
    // Closed after the handler returns, rent to `owner`.
    #[account(
        mut,
        close(to = owner),
        seeds(market, MarketUser::owner_of(&market_user), bump = market_user.bump())
    )]
    pub market_user: Pda<Account<MarketUser>>,

    #[account(mut)]
    pub owner: Signer,
}

#[inline(always)]
pub fn handle_close_market_user(accounts: &mut CloseMarketUserAccountConstraints) -> Result<()> {
    let market_user = &accounts.market_user;

    require!(
        MarketUser::owner_of(market_user) == accounts.owner.address(),
        OrderBookError::Unauthorized
    );

    require!(
        market_user.open_orders_len() == 0
            && market_user.unsettled_base() == 0
            && market_user.unsettled_quote() == 0,
        OrderBookError::MarketUserNotClosable
    );

    Ok(())
}
