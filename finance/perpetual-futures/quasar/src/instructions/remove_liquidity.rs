use {
    crate::{
        LpMintPda,
        constants::MINIMUM_LIQUIDITY,
        instructions::shared::{
            Rounding, err, error, refresh_price_and_funding_within_band, traders_accrued_funding,
            traders_unrealized_pnl,
        },
        state::Pool,
        token_calls::transfer_checked,
    },
    quasar_lang::prelude::*,
    quasar_spl::prelude::*,
};

#[derive(Accounts)]
pub struct RemoveLiquidity {
    #[account(mut)]
    pub provider: Signer,
    #[account(
        mut,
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
    #[account(mut, seeds(pool))]
    pub lp_mint: Pda<InterfaceAccount<Mint>, LpMintPda>,
    #[account(mut)]
    pub custody_vault: InterfaceAccount<TokenAccount>,
    #[account(
        init(payer = provider, idempotent),
        token(mint = collateral_mint, authority = provider),
    )]
    pub provider_collateral: InterfaceAccount<TokenAccount>,
    #[account(mut)]
    pub provider_lp: InterfaceAccount<TokenAccount>,
    pub token_program: Program<Token>,
    pub system_program: Program<SystemProgram>,
    pub clock: Sysvar<Clock>,
}

#[inline(always)]
pub fn handle_remove_liquidity(
    accounts: &mut RemoveLiquidity,
    shares: u64,
    minimum_amount_out: u64,
) -> Result<()> {
    if shares == 0 {
        return Err(err(error::ZERO_AMOUNT));
    }

    let slot = accounts.clock.slot();
    let unix_timestamp = accounts.clock.unix_timestamp();
    let price = refresh_price_and_funding_within_band(
        &mut accounts.pool,
        &accounts.oracle_feed,
        slot,
        unix_timestamp,
    )?;

    let lp_supply = accounts.lp_mint.supply();
    let traders = traders_unrealized_pnl(
        accounts.pool.long_size(),
        accounts.pool.long_size_scaled(),
        accounts.pool.short_size(),
        accounts.pool.short_size_scaled(),
        price,
        // Rounded up, so the pool is valued low and a fraction of a minor
        // unit lowers what a share redeems for.
        Rounding::Up,
    )?;
    // Funding the open positions have accrued, rounded down with the pool.
    let funding = traders_accrued_funding(&accounts.pool, Rounding::Down)?;
    let aum = (accounts.pool.liquidity() as i128)
        .checked_sub(traders)
        .ok_or(ProgramError::ArithmeticOverflow)?
        .checked_add(funding)
        .ok_or(ProgramError::ArithmeticOverflow)?;
    if aum <= 0 {
        return Err(err(error::POOL_INSOLVENT));
    }

    // The withheld minimum counts as shares nobody holds, as it does in
    // add_liquidity, so its slice of the pool never leaves.
    let total_shares = (lp_supply as u128)
        .checked_add(MINIMUM_LIQUIDITY as u128)
        .ok_or(ProgramError::ArithmeticOverflow)?;
    let amount_out = (shares as u128)
        .checked_mul(aum as u128)
        .ok_or(ProgramError::ArithmeticOverflow)?
        .checked_div(total_shares)
        .ok_or(ProgramError::ArithmeticOverflow)?;
    let amount_out = u64::try_from(amount_out).map_err(|_| ProgramError::ArithmeticOverflow)?;

    if amount_out == 0 {
        return Err(err(error::AMOUNT_ROUNDS_TO_ZERO));
    }
    // Shares are priced against assets-under-management, which counts traders'
    // unrealized losses and accrued funding as the providers' gain. Both are
    // still in the traders' collateral until their positions close, so a
    // withdrawal is capped at `liquidity`, the tokens the providers own now.
    // While traders are up instead, the pricing already keeps a withdrawal
    // below `liquidity` minus their profit, leaving that profit's backing in
    // the pool.
    if amount_out > accounts.pool.liquidity() {
        return Err(err(error::INSUFFICIENT_LIQUIDITY));
    }
    if amount_out < minimum_amount_out {
        return Err(err(error::SLIPPAGE_EXCEEDED));
    }

    let new_liquidity = accounts
        .pool
        .liquidity()
        .checked_sub(amount_out)
        .ok_or(ProgramError::ArithmeticOverflow)?;
    accounts.pool.set_liquidity(new_liquidity)?;

    token::burn(
        &accounts.token_program,
        &mut accounts.provider_lp,
        &mut accounts.lp_mint,
        &accounts.provider,
        shares,
    )
    .invoke()?;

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
        &mut accounts.provider_collateral,
        &accounts.pool,
        amount_out,
        decimals,
    )
    .invoke_signed(&signer)?;

    Ok(())
}
