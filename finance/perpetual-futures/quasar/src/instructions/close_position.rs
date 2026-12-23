use {
    crate::{
        constants::SIDE_LONG,
        instructions::shared::{
            apply_haircut, basis_points_of, credit_fee, err, error, haircut_ratio,
            position_funding, position_pnl, refresh_price_and_funding_within_band,
        },
        state::{Pool, Position, PositionView},
        token_calls::transfer_checked,
    },
    quasar_lang::{error::Error, prelude::*},
    quasar_spl::prelude::*,
};

#[derive(Accounts)]
pub struct ClosePosition {
    #[account(mut)]
    pub owner: Signer,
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
    // The stored `owner` is checked with `check(..)` rather than
    // `has_one(owner)`: Quasar 0.2.0's `has_one(owner)` calls
    // `position.owner()`, which resolves to `Wrapper::owner`, the program that
    // owns the account, not the stored field. The check fails with the same
    // `HasOne` error.
    #[account(
        mut,
        check(PositionView::owner(&position) == owner.address() @ Error::HasOne),
        seeds(pool, owner, bump = position.bump()),
        close(to = owner),
    )]
    pub position: Pda<Account<Position>>,
    /// CHECK: bound to the pool via its seeds.
    pub oracle_feed: UncheckedAccount,
    pub collateral_mint: InterfaceAccount<Mint>,
    #[account(mut)]
    pub custody_vault: InterfaceAccount<TokenAccount>,
    #[account(mut)]
    pub trader_collateral: InterfaceAccount<TokenAccount>,
    pub token_program: Program<Token>,
    pub system_program: Program<SystemProgram>,
    pub clock: Sysvar<Clock>,
}

#[inline(always)]
pub fn handle_close_position(accounts: &mut ClosePosition, minimum_payout: u64) -> Result<()> {
    let slot = accounts.clock.slot();
    let unix_timestamp = accounts.clock.unix_timestamp();
    let price = refresh_price_and_funding_within_band(
        &mut accounts.pool,
        &accounts.oracle_feed,
        slot,
        unix_timestamp,
    )?;

    let side = accounts.position.side();
    let size = accounts.position.size();
    let entry_price = accounts.position.entry_price();
    let collateral = accounts.position.collateral();
    let size_scaled = accounts.position.size_scaled();
    let entry_funding = accounts.position.entry_funding();
    let entry_slot = accounts.position.entry_slot();

    let pnl = position_pnl(side, size, entry_price, price)?;
    let funding = position_funding(
        side,
        size,
        entry_funding,
        accounts.pool.cumulative_funding(),
    )?;
    // Net profit/loss against funding first. What the pool owes the position on
    // net (`pnl - funding > 0`) is junior and is paid out of liquidity and the
    // insurance fund up to the haircut ratio `h`. What the position owes the
    // pool on net (`pnl - funding <= 0`) is senior and settles in full against
    // its collateral. Netting before applying the haircut ensures a position
    // that loses on price while owed funding, or profits on price while owing
    // funding, is never haircut on one leg while charged in full on the other,
    // which would make a healthy position uncloseable while liquidation still
    // considers it healthy.
    let net_pnl = pnl
        .checked_sub(funding)
        .ok_or(ProgramError::ArithmeticOverflow)?;
    let junior_claim = net_pnl.max(0);
    let senior_charges = net_pnl
        .min(0)
        .checked_neg()
        .ok_or(ProgramError::ArithmeticOverflow)?;

    // The haircut is computed while this position is still in the per-side
    // accumulators, so its own profit counts toward the liability and it is
    // paid the same fraction as any other winner closing at this price. Its
    // own claim is passed too: if open losers offset its profit in the
    // aggregate, or the pool also owes it funding, the haircut is sized
    // against that claim, so the payment is at most the backing and the close
    // is never refused for lack of it.
    let haircut = haircut_ratio(&accounts.pool, price, junior_claim)?;
    // A profit is paid only once the position has been open for the pool's
    // warm-up, and then only the haircut fraction of the claim. A loss settles
    // in full, at any time.
    if pnl > 0 {
        let matured_at = entry_slot
            .checked_add(accounts.pool.profit_warmup_slots())
            .ok_or(ProgramError::ArithmeticOverflow)?;
        if slot < matured_at {
            return Err(err(error::PROFIT_NOT_MATURED));
        }
    }
    let paid_claim = apply_haircut(junior_claim, haircut)?;
    let equity = (collateral as i128)
        .checked_add(paid_claim)
        .ok_or(ProgramError::ArithmeticOverflow)?
        .checked_sub(senior_charges)
        .ok_or(ProgramError::ArithmeticOverflow)?;

    let close_fee = basis_points_of(size, accounts.pool.close_fee_bps())?;
    let payout = equity
        .checked_sub(close_fee as i128)
        .ok_or(ProgramError::ArithmeticOverflow)?;
    if payout <= 0 {
        return Err(err(error::POSITION_NOT_HEALTHY));
    }
    let payout = u64::try_from(payout).map_err(|_| ProgramError::ArithmeticOverflow)?;
    if payout < minimum_payout {
        return Err(err(error::SLIPPAGE_EXCEEDED));
    }

    remove_open_interest(&mut accounts.pool, side, size, size_scaled, entry_funding)?;

    let new_total_collateral = accounts
        .pool
        .total_collateral()
        .checked_sub(collateral)
        .ok_or(ProgramError::ArithmeticOverflow)?;
    accounts.pool.set_total_collateral(new_total_collateral)?;

    // Liquidity providers are the counterparty: they pay the haircut part of
    // the trader's net claim, and receive the trader's net charge in full. The
    // part of a claim the haircut withholds stays in `liquidity`. A payment
    // larger than `liquidity` takes the rest from the insurance fund, which the
    // haircut counted as backing. The haircut keeps the payment within both;
    // `POOL_INSOLVENT` remains as a defensive check.
    let liquidity_delta = senior_charges
        .checked_sub(paid_claim)
        .ok_or(ProgramError::ArithmeticOverflow)?;
    let new_liquidity = (accounts.pool.liquidity() as i128)
        .checked_add(liquidity_delta)
        .ok_or(ProgramError::ArithmeticOverflow)?;
    if new_liquidity < 0 {
        let shortfall = u64::try_from(new_liquidity.unsigned_abs())
            .map_err(|_| ProgramError::ArithmeticOverflow)?;
        let new_insurance_fund = accounts
            .pool
            .insurance_fund()
            .checked_sub(shortfall)
            .ok_or_else(|| err(error::POOL_INSOLVENT))?;
        accounts.pool.set_insurance_fund(new_insurance_fund)?;
        accounts.pool.set_liquidity(0)?;
    } else {
        accounts.pool.set_liquidity(
            u64::try_from(new_liquidity).map_err(|_| ProgramError::ArithmeticOverflow)?,
        )?;
    }
    credit_fee(&mut accounts.pool, close_fee)?;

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
        &mut accounts.trader_collateral,
        &accounts.pool,
        payout,
        decimals,
    )
    .invoke_signed(&signer)?;

    Ok(())
}

/// Subtract a position's open interest from the pool's per-side accumulators.
pub fn remove_open_interest(
    pool: &mut Account<Pool>,
    side: u8,
    size: u64,
    size_scaled: u128,
    entry_funding: i128,
) -> Result<()> {
    let entry_funding_weight = (size as i128)
        .checked_mul(entry_funding)
        .ok_or(ProgramError::ArithmeticOverflow)?;
    if side == SIDE_LONG {
        let long_size = pool
            .long_size()
            .checked_sub(size as u128)
            .ok_or(ProgramError::ArithmeticOverflow)?;
        pool.set_long_size(long_size)?;
        let long_scaled = pool
            .long_size_scaled()
            .checked_sub(size_scaled)
            .ok_or(ProgramError::ArithmeticOverflow)?;
        pool.set_long_size_scaled(long_scaled)?;
        let net_entry_funding = pool
            .net_entry_funding()
            .checked_sub(entry_funding_weight)
            .ok_or(ProgramError::ArithmeticOverflow)?;
        pool.set_net_entry_funding(net_entry_funding)?;
    } else {
        let short_size = pool
            .short_size()
            .checked_sub(size as u128)
            .ok_or(ProgramError::ArithmeticOverflow)?;
        pool.set_short_size(short_size)?;
        let short_scaled = pool
            .short_size_scaled()
            .checked_sub(size_scaled)
            .ok_or(ProgramError::ArithmeticOverflow)?;
        pool.set_short_size_scaled(short_scaled)?;
        let net_entry_funding = pool
            .net_entry_funding()
            .checked_add(entry_funding_weight)
            .ok_or(ProgramError::ArithmeticOverflow)?;
        pool.set_net_entry_funding(net_entry_funding)?;
    }
    Ok(())
}
