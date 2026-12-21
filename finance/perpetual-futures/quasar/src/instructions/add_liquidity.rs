use {
    crate::{
        constants::MINIMUM_LIQUIDITY,
        instructions::shared::{
            err, error, refresh_price_and_funding_within_band, traders_accrued_funding,
            traders_unrealized_pnl, Rounding,
        },
        state::Pool,
        LpMintPda,
    },
    quasar_lang::cpi::Seed,
    quasar_lang::{prelude::*, sysvars::clock::Clock},
    quasar_spl::prelude::*,
};

#[derive(Accounts)]
pub struct AddLiquidity {
    #[account(mut)]
    pub provider: Signer,
    #[account(
        mut,
        address = Pool::seeds(collateral_mint.address(), oracle_feed.address()),
        has_one(custody_vault),
    )]
    pub pool: Account<Pool>,
    /// CHECK: bound to the pool via its seeds (the pool PDA is derived from it).
    pub oracle_feed: UncheckedAccount,
    pub collateral_mint: Account<Mint>,
    #[account(mut, address = LpMintPda::seeds(pool.address()))]
    pub lp_mint: InterfaceAccount<Mint>,
    #[account(mut)]
    pub custody_vault: Account<Token>,
    #[account(mut)]
    pub provider_collateral: Account<Token>,
    #[account(
        mut,
        init(idempotent),
        payer = provider,
        token(mint = lp_mint, authority = provider, token_program = token_program),
    )]
    pub provider_lp: Account<Token>,
    pub token_program: Program<TokenProgram>,
    pub system_program: Program<SystemProgram>,
    pub clock: Sysvar<Clock>,
}

#[inline(always)]
pub fn handle_add_liquidity(
    accounts: &mut AddLiquidity,
    amount: u64,
    minimum_shares_out: u64,
    bumps: &AddLiquidityBumps,
) -> Result<(), ProgramError> {
    if amount == 0 {
        return Err(err(error::ZERO_AMOUNT));
    }

    let slot = accounts.clock.slot.get();
    let unix_timestamp = accounts.clock.unix_timestamp.get();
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
    let shares: u64 = if lp_supply == 0 && accounts.pool.liquidity.get() == 0 {
        amount
            .checked_sub(MINIMUM_LIQUIDITY)
            .ok_or_else(|| err(error::DEPOSIT_TOO_SMALL))?
    } else {
        let traders = traders_unrealized_pnl(
            accounts.pool.long_size.get(),
            accounts.pool.long_size_scaled.get(),
            accounts.pool.short_size.get(),
            accounts.pool.short_size_scaled.get(),
            price,
            // Rounded down, so the pool is valued high and a fraction of a
            // minor unit raises the price of a share rather than lowering it.
            Rounding::Down,
        )?;
        // Funding the open positions have accrued, rounded up with the pool.
        let funding = traders_accrued_funding(&accounts.pool, Rounding::Up)?;
        let aum = (accounts.pool.liquidity.get() as i128)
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
        .liquidity
        .get()
        .checked_add(amount)
        .ok_or(ProgramError::ArithmeticOverflow)?;
    accounts.pool.liquidity.set(new_liquidity);

    accounts
        .token_program
        .transfer_checked(
            &accounts.provider_collateral,
            &accounts.collateral_mint,
            &accounts.custody_vault,
            &accounts.provider,
            amount,
            accounts.collateral_mint.decimals(),
        )
        .invoke()?;

    // The pool signs the CPI below with its own seeds.
    let bump = [bumps.pool];
    let seeds: &[Seed] = &[
        Seed::from(b"pool".as_ref()),
        Seed::from(accounts.collateral_mint.address().as_ref()),
        Seed::from(accounts.oracle_feed.address().as_ref()),
        Seed::from(&bump as &[u8]),
    ];
    accounts
        .token_program
        .mint_to(
            &accounts.lp_mint,
            &accounts.provider_lp,
            &accounts.pool,
            shares,
        )
        .invoke_signed(seeds)?;

    Ok(())
}
