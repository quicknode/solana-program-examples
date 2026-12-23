use {
    crate::{instructions::shared::refresh_price_and_funding, state::Pool},
    quasar_lang::prelude::*,
    quasar_spl::prelude::*,
};

#[derive(Accounts)]
pub struct UpdatePriceAverage {
    /// Anyone may update the average: the result depends only on the oracle
    /// price and the clock, never on who calls.
    pub caller: Signer,
    #[account(mut, seeds(
            collateral_mint,
            oracle_feed,
            pool.authority(),
            pool.pool_id(),
            bump = pool.bump()
        ))]
    pub pool: Pda<Account<Pool>>,
    /// CHECK: bound to the pool via its seeds.
    pub oracle_feed: UncheckedAccount,
    pub collateral_mint: InterfaceAccount<Mint>,
    pub clock: Sysvar<Clock>,
}

#[inline(always)]
pub fn handle_update_price_average(accounts: &mut UpdatePriceAverage) -> Result<()> {
    let slot = accounts.clock.slot();
    let unix_timestamp = accounts.clock.unix_timestamp();
    refresh_price_and_funding(
        &mut accounts.pool,
        &accounts.oracle_feed,
        slot,
        unix_timestamp,
    )?;
    Ok(())
}
