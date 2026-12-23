use {
    crate::{
        instructions::shared::{err, error},
        state::Pool,
        token_calls::transfer_checked,
    },
    quasar_lang::prelude::*,
    quasar_spl::prelude::*,
};

#[derive(Accounts)]
pub struct CollectFees {
    #[account(mut)]
    pub authority: Signer,
    #[account(
        mut,
        has_one(authority),
        seeds(
            collateral_mint,
            oracle_feed,
            pool.authority(),
            pool.pool_id(),
            bump = pool.bump()
        ),
        has_one(custody_vault),
    )]
    pub pool: Pda<Account<Pool>>,
    /// CHECK: bound to the pool via its seeds.
    pub oracle_feed: UncheckedAccount,
    pub collateral_mint: InterfaceAccount<Mint>,
    #[account(mut)]
    pub custody_vault: InterfaceAccount<TokenAccount>,
    #[account(
        init(payer = authority, idempotent),
        token(mint = collateral_mint, authority = authority),
    )]
    pub authority_collateral: InterfaceAccount<TokenAccount>,
    pub token_program: Program<Token>,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
pub fn handle_collect_fees(accounts: &mut CollectFees) -> Result<()> {
    let amount = accounts.pool.program_fees();
    if amount == 0 {
        return Err(err(error::NOTHING_TO_CLAIM));
    }
    accounts.pool.set_program_fees(0)?;

    // The pool signs the CPI below with its own seeds and stored bump:
    // ["pool", collateral_mint, oracle_feed, authority, pool_id, bump].
    let pool_collateral_mint = *accounts.pool.collateral_mint();
    let pool_oracle_feed = *accounts.pool.oracle_feed();
    let pool_creator = *accounts.pool.authority();
    let pool_id = accounts.pool.pool_id();
    let signer = Pool::seeds(
        &pool_collateral_mint,
        &pool_oracle_feed,
        &pool_creator,
        &pool_id,
    )
    .with_bump(accounts.pool.bump());
    let decimals = accounts.collateral_mint.decimals();
    transfer_checked(
        &accounts.token_program,
        &mut accounts.custody_vault,
        &accounts.collateral_mint,
        &mut accounts.authority_collateral,
        &accounts.pool,
        amount,
        decimals,
    )
    .invoke_signed(&signer)?;

    Ok(())
}
