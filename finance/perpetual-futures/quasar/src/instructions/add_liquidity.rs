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
pub struct AddLiquidity {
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
    /// CHECK: bound to the pool via its seeds (the pool PDA is derived from it).
    pub oracle_feed: UncheckedAccount,
    pub collateral_mint: InterfaceAccount<Mint>,
    #[account(mut, seeds(pool))]
    pub lp_mint: Pda<InterfaceAccount<Mint>, LpMintPda>,
    #[account(mut)]
    pub custody_vault: InterfaceAccount<TokenAccount>,
    #[account(mut)]
    pub provider_collateral: InterfaceAccount<TokenAccount>,
    #[account(
        init(payer = provider, idempotent),
        token(mint = lp_mint, authority = provider),
    )]
    pub provider_lp: InterfaceAccount<TokenAccount>,
    pub token_program: Program<Token>,
    pub system_program: Program<SystemProgram>,
    pub clock: Sysvar<Clock>,
}

#[inline(always)]
pub fn handle_add_liquidity(
    accounts: &mut AddLiquidity,
    amount: u64,
    minimum_shares_out: u64,
) -> Result<()> {
    if amount == 0 {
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
    // Bootstrap only an empty pool. Once any deposit has landed, the withheld
    // minimum's slice stays in `liquidity` even if every provider leaves, and
    // later deposits are priced against it.
    let shares: u64 = if lp_supply == 0 && accounts.pool.liquidity() == 0 {
        amount
            .checked_sub(MINIMUM_LIQUIDITY)
            .ok_or_else(|| err(error::DEPOSIT_TOO_SMALL))?
    } else {
        let traders = traders_unrealized_pnl(
            accounts.pool.long_size(),
            accounts.pool.long_size_scaled(),
            accounts.pool.short_size(),
            accounts.pool.short_size_scaled(),
            price,
            // Rounded down, so the pool is valued high and a fraction of a
            // minor unit raises the price of a share rather than lowering it.
            Rounding::Down,
        )?;
        // Funding the open positions have accrued, rounded up with the pool.
        let funding = traders_accrued_funding(&accounts.pool, Rounding::Up)?;
        let aum = (accounts.pool.liquidity() as i128)
            .checked_sub(traders)
            .ok_or(ProgramError::ArithmeticOverflow)?
            .checked_add(funding)
            .ok_or(ProgramError::ArithmeticOverflow)?;
        if aum <= 0 {
            return Err(err(error::POOL_INSOLVENT));
        }
        // The withheld minimum counts as shares nobody holds, here and in
        // remove_liquidity. A provider who is also the only trader can grow
        // `liquidity` with their own funding payments and losses; with the
        // minimum in the divisor, an attacker's single share is 1 of 1_001 and
        // whatever they pay in is spread across shares they cannot redeem.
        let total_shares = (lp_supply as u128)
            .checked_add(MINIMUM_LIQUIDITY as u128)
            .ok_or(ProgramError::ArithmeticOverflow)?;
        let computed = (amount as u128)
            .checked_mul(total_shares)
            .ok_or(ProgramError::ArithmeticOverflow)?
            .checked_div(aum as u128)
            .ok_or(ProgramError::ArithmeticOverflow)?;
        u64::try_from(computed).map_err(|_| ProgramError::ArithmeticOverflow)?
    };

    if shares == 0 {
        return Err(err(error::AMOUNT_ROUNDS_TO_ZERO));
    }
    if shares < minimum_shares_out {
        return Err(err(error::SLIPPAGE_EXCEEDED));
    }

    let new_liquidity = accounts
        .pool
        .liquidity()
        .checked_add(amount)
        .ok_or(ProgramError::ArithmeticOverflow)?;
    accounts.pool.set_liquidity(new_liquidity)?;

    let decimals = accounts.collateral_mint.decimals();
    transfer_checked(
        &accounts.token_program,
        &mut accounts.provider_collateral,
        &accounts.collateral_mint,
        &mut accounts.custody_vault,
        &accounts.provider,
        amount,
        decimals,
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
    token::mint_to(
        &accounts.token_program,
        &mut accounts.lp_mint,
        &mut accounts.provider_lp,
        &accounts.pool,
        shares,
    )
    .invoke_signed(&signer)?;

    Ok(())
}
