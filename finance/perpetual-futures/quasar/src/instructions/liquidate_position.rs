use {
    crate::{
        instructions::{
            close_position::remove_open_interest,
            shared::{
                basis_points_of, credit_fee, err, error, position_funding, position_pnl,
                refresh_price_and_funding,
            },
        },
        state::{Pool, Position},
    },
    quasar_lang::cpi::Seed,
    quasar_lang::{prelude::*, sysvars::clock::Clock},
    quasar_spl::prelude::*,
};

#[derive(Accounts)]
pub struct LiquidatePosition {
    #[account(mut)]
    pub liquidator: Signer,
    /// CHECK: the position owner; receives the rent refund and any equity left.
    #[account(mut)]
    pub owner: UncheckedAccount,
    #[account(
        mut,
        address = Pool::seeds(collateral_mint.address(), oracle_feed.address()),
        has_one(custody_vault),
    )]
    pub pool: Account<Pool>,
    #[account(
        mut,
        has_one(owner),
        address = Position::seeds(pool.address(), owner.address()),
        close(dest = owner),
    )]
    pub position: Account<Position>,
    /// CHECK: bound to the pool via its seeds.
    pub oracle_feed: UncheckedAccount,
    pub collateral_mint: Account<Mint>,
    #[account(mut)]
    pub custody_vault: Account<Token>,
    /// Receives whatever equity is left after the liquidator's fee. The
    /// liquidator names this account, so it must be checked to be the
    /// trader's: left unconstrained, a liquidator could name a token account
    /// of their own and take the refund as well as the fee. It need not be the
    /// owner's associated token account, an address the trader could make
    /// unusable (by reassigning the account there) to block liquidation.
    #[account(
        mut,
        token(mint = collateral_mint, authority = owner, token_program = token_program),
    )]
    pub trader_collateral: Account<Token>,
    #[account(
        mut,
        init(idempotent),
        payer = liquidator,
        token(mint = collateral_mint, authority = liquidator, token_program = token_program),
    )]
    pub liquidator_collateral: Account<Token>,
    pub token_program: Program<TokenProgram>,
    pub system_program: Program<SystemProgram>,
    pub clock: Sysvar<Clock>,
}

#[inline(always)]
pub fn handle_liquidate_position(
    accounts: &mut LiquidatePosition,
    bumps: &LiquidatePositionBumps,
) -> Result<(), ProgramError> {
    let slot = accounts.clock.slot.get();
    let unix_timestamp = accounts.clock.unix_timestamp.get();
    let price = refresh_price_and_funding(
        &mut accounts.pool,
        &accounts.oracle_feed,
        slot,
        unix_timestamp,
    )?;

    let side = accounts.position.side;
    let size = accounts.position.size.get();
    let entry_price = accounts.position.entry_price.get();
    let collateral = accounts.position.collateral.get();
    let size_scaled = accounts.position.size_scaled.get();
    let entry_funding = accounts.position.entry_funding.get();

    let pnl = position_pnl(side, size, entry_price, price)?;
    let funding = position_funding(
        side,
        size,
        entry_funding,
        accounts.pool.cumulative_funding.get(),
    )?;
    let equity = (collateral as i128)
        .checked_add(pnl)
        .ok_or(ProgramError::ArithmeticOverflow)?
        .checked_sub(funding)
        .ok_or(ProgramError::ArithmeticOverflow)?;

    // Liquidatable only once equity has fallen to or below the maintenance
    // margin, rounded up against the trader. A healthy position can only be
    // closed by its owner.
    let maintenance = basis_points_of(size, accounts.pool.maintenance_margin_bps.get())?;
    if equity > maintenance as i128 {
        return Err(err(error::POSITION_HEALTHY));
    }

    // What equity remains is split in this order: the close fee, the
    // liquidator's reward, then the trader's refund. The close fee comes
    // first so that a trader cannot avoid it by liquidating their own
    // position from a second wallet and collecting both the reward and the
    // refund. Whatever part of either fee the equity cannot cover is
    // forgiven: neither the insurance fund nor the liquidity providers pay it.
    let remaining_equity =
        u64::try_from(equity.max(0)).map_err(|_| ProgramError::ArithmeticOverflow)?;
    let liquidation_fee = basis_points_of(size, accounts.pool.liquidation_fee_bps.get())?;
    let close_fee = basis_points_of(size, accounts.pool.close_fee_bps.get())?.min(remaining_equity);
    let equity_after_close_fee = remaining_equity
        .checked_sub(close_fee)
        .ok_or(ProgramError::ArithmeticOverflow)?;
    let liquidator_payout = liquidation_fee.min(equity_after_close_fee);
    let trader_refund = equity_after_close_fee
        .checked_sub(liquidator_payout)
        .ok_or(ProgramError::ArithmeticOverflow)?;
    credit_fee(&mut accounts.pool, close_fee)?;

    remove_open_interest(&mut accounts.pool, side, size, size_scaled, entry_funding)?;

    let new_total_collateral = accounts
        .pool
        .total_collateral
        .get()
        .checked_sub(collateral)
        .ok_or(ProgramError::ArithmeticOverflow)?;
    accounts.pool.total_collateral.set(new_total_collateral);

    // A position whose equity is below zero lost more than its collateral. The
    // insurance fund pays that deficit as far as it can, and the liquidity
    // providers bear only the rest.
    let deficit = u64::try_from(equity.min(0).unsigned_abs())
        .map_err(|_| ProgramError::ArithmeticOverflow)?;
    let insurance_payment = deficit.min(accounts.pool.insurance_fund.get());
    let new_insurance_fund = accounts
        .pool
        .insurance_fund
        .get()
        .checked_sub(insurance_payment)
        .ok_or(ProgramError::ArithmeticOverflow)?;
    accounts.pool.insurance_fund.set(new_insurance_fund);

    // The pool keeps the position's collateral minus whatever equity is paid
    // out. The close fee is part of that equity: it leaves `liquidity` for
    // the insurance fund and program fees without leaving the vault. The
    // insurance fund's payment toward the deficit moves, inside
    // the vault, from `insurance_fund` to `liquidity`.
    let liquidity_delta = (collateral as i128)
        .checked_sub(remaining_equity as i128)
        .ok_or(ProgramError::ArithmeticOverflow)?
        .checked_add(insurance_payment as i128)
        .ok_or(ProgramError::ArithmeticOverflow)?;
    let new_liquidity = (accounts.pool.liquidity.get() as i128)
        .checked_add(liquidity_delta)
        .ok_or(ProgramError::ArithmeticOverflow)?;
    if new_liquidity < 0 {
        return Err(err(error::POOL_INSOLVENT));
    }
    accounts
        .pool
        .liquidity
        .set(u64::try_from(new_liquidity).map_err(|_| ProgramError::ArithmeticOverflow)?);

    // The pool signs the CPI below with its own seeds.
    let bump = [bumps.pool];
    let seeds: &[Seed] = &[
        Seed::from(b"pool".as_ref()),
        Seed::from(accounts.collateral_mint.address().as_ref()),
        Seed::from(accounts.oracle_feed.address().as_ref()),
        Seed::from(&bump as &[u8]),
    ];

    if liquidator_payout > 0 {
        accounts
            .token_program
            .transfer_checked(
                &accounts.custody_vault,
                &accounts.collateral_mint,
                &accounts.liquidator_collateral,
                &accounts.pool,
                liquidator_payout,
                accounts.collateral_mint.decimals(),
            )
            .invoke_signed(seeds)?;
    }
    if trader_refund > 0 {
        accounts
            .token_program
            .transfer_checked(
                &accounts.custody_vault,
                &accounts.collateral_mint,
                &accounts.trader_collateral,
                &accounts.pool,
                trader_refund,
                accounts.collateral_mint.decimals(),
            )
            .invoke_signed(seeds)?;
    }

    Ok(())
}
