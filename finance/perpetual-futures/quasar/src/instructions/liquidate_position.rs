use {
    crate::{
        instructions::{
            close_position::remove_open_interest,
            shared::{
                basis_points_of, credit_fee, err, error, position_funding, position_pnl,
                refresh_price_and_funding,
            },
        },
        state::{Pool, Position, PositionView},
        token_calls::transfer_checked,
    },
    quasar_lang::{error::Error, prelude::*},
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
    /// Receives whatever equity is left after the liquidator's fee. The
    /// liquidator names this account, so it must be checked to be the
    /// trader's: left unconstrained, a liquidator could name a token account
    /// of their own and take the refund as well as the fee. It need not be the
    /// owner's associated token account, an address the trader could make
    /// unusable (by reassigning the account there) to block liquidation.
    #[account(mut, token(mint = collateral_mint, authority = owner))]
    pub trader_collateral: InterfaceAccount<TokenAccount>,
    #[account(
        init(payer = liquidator, idempotent),
        token(mint = collateral_mint, authority = liquidator),
    )]
    pub liquidator_collateral: InterfaceAccount<TokenAccount>,
    pub token_program: Program<Token>,
    pub system_program: Program<SystemProgram>,
    pub clock: Sysvar<Clock>,
}

#[inline(always)]
pub fn handle_liquidate_position(accounts: &mut LiquidatePosition) -> Result<()> {
    let slot = accounts.clock.slot();
    let unix_timestamp = accounts.clock.unix_timestamp();
    let price = refresh_price_and_funding(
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

    let pnl = position_pnl(side, size, entry_price, price)?;
    let funding = position_funding(
        side,
        size,
        entry_funding,
        accounts.pool.cumulative_funding(),
    )?;
    let equity = (collateral as i128)
        .checked_add(pnl)
        .ok_or(ProgramError::ArithmeticOverflow)?
        .checked_sub(funding)
        .ok_or(ProgramError::ArithmeticOverflow)?;

    // Liquidatable only once equity has fallen to or below the maintenance
    // margin, rounded up against the trader. A healthy position can only be
    // closed by its owner.
    let maintenance = basis_points_of(size, accounts.pool.maintenance_margin_bps())?;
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
    let liquidation_fee = basis_points_of(size, accounts.pool.liquidation_fee_bps())?;
    let close_fee = basis_points_of(size, accounts.pool.close_fee_bps())?.min(remaining_equity);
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
        .total_collateral()
        .checked_sub(collateral)
        .ok_or(ProgramError::ArithmeticOverflow)?;
    accounts.pool.set_total_collateral(new_total_collateral)?;

    // A position whose equity is below zero lost more than its collateral. The
    // insurance fund pays that deficit as far as it can, and the liquidity
    // providers bear only the rest.
    let deficit = u64::try_from(equity.min(0).unsigned_abs())
        .map_err(|_| ProgramError::ArithmeticOverflow)?;
    let insurance_payment = deficit.min(accounts.pool.insurance_fund());
    let new_insurance_fund = accounts
        .pool
        .insurance_fund()
        .checked_sub(insurance_payment)
        .ok_or(ProgramError::ArithmeticOverflow)?;
    accounts.pool.set_insurance_fund(new_insurance_fund)?;

    // The pool keeps the position's collateral minus whatever equity is paid
    // out. The close fee is part of that equity: it leaves `liquidity` for
    // the insurance fund and program fees without leaving the vault. The
    // insurance fund's payment toward the deficit moves, inside the vault,
    // from `insurance_fund` to `liquidity`.
    let liquidity_delta = (collateral as i128)
        .checked_sub(remaining_equity as i128)
        .ok_or(ProgramError::ArithmeticOverflow)?
        .checked_add(insurance_payment as i128)
        .ok_or(ProgramError::ArithmeticOverflow)?;
    let new_liquidity = (accounts.pool.liquidity() as i128)
        .checked_add(liquidity_delta)
        .ok_or(ProgramError::ArithmeticOverflow)?;
    if new_liquidity < 0 {
        return Err(err(error::POOL_INSOLVENT));
    }
    accounts.pool.set_liquidity(
        u64::try_from(new_liquidity).map_err(|_| ProgramError::ArithmeticOverflow)?,
    )?;

    // The pool signs the CPIs below with its own seeds and stored bump:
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

    if liquidator_payout > 0 {
        transfer_checked(
            &accounts.token_program,
            &mut accounts.custody_vault,
            &accounts.collateral_mint,
            &mut accounts.liquidator_collateral,
            &accounts.pool,
            liquidator_payout,
            decimals,
        )
        .invoke_signed(&signer)?;
        // The call above is built by hand, so Quasar checks the vault again
        // (`reload()`) before it is passed to the refund below.
        accounts.custody_vault.reload()?;
    }
    if trader_refund > 0 {
        transfer_checked(
            &accounts.token_program,
            &mut accounts.custody_vault,
            &accounts.collateral_mint,
            &mut accounts.trader_collateral,
            &accounts.pool,
            trader_refund,
            decimals,
        )
        .invoke_signed(&signer)?;
    }

    Ok(())
}
