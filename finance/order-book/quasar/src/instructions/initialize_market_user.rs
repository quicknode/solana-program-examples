use quasar_lang::prelude::*;

use crate::state::{Market, MarketUser, OPEN_ORDERS_BYTES};

#[derive(Accounts)]
pub struct InitializeMarketUserAccountConstraints {
    #[account(mut)]
    pub owner: Signer,

    pub market: Account<Market>,

    #[account(init(payer = owner), seeds(market, owner))]
    pub market_user: Pda<Account<MarketUser>>,

    pub rent: Sysvar<Rent>,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
pub fn handle_initialize_market_user(
    accounts: &mut InitializeMarketUserAccountConstraints,
) -> Result<()> {
    let bump = accounts.market_user.bump();
    accounts.market_user.set_inner(&MarketUser {
        market: *accounts.market.address(),
        owner: *accounts.owner.address(),
        unsettled_base: 0,
        unsettled_quote: 0,
        open_orders_len: 0,
        bump,
        open_orders: [0u8; OPEN_ORDERS_BYTES],
    })?;
    Ok(())
}
