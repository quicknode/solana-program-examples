use anchor_lang::prelude::*;
use anchor_spl::{
    associated_token::AssociatedToken,
    token,
    token_interface::{transfer_checked, Mint, TokenAccount, TokenInterface, TransferChecked},
};

use crate::constants::{POOL_SEED, POSITION_SEED, VAULT_SEED};
use crate::errors::PerpError;
use crate::instructions::shared::{
    basis_points_of, credit_fee, refresh_price_and_funding, settle_position,
};
use crate::state::{Pool, Position};

pub fn handle_liquidate_position(
    context: &mut Context<LiquidatePositionAccountConstraints>,
) -> Result<()> {
    let pool = &mut context.accounts.pool;
    let price = refresh_price_and_funding(pool, &context.accounts.oracle_feed)?;

    let position = &context.accounts.position;
    let position_size = position.size;
    let position_collateral = position.collateral;
    let settlement = settle_position(pool, position, price)?;

    // Liquidatable only once equity has fallen to or below the maintenance
    // margin, rounded up against the trader. A healthy position can only be
    // closed by its owner.
    let maintenance = basis_points_of(position_size, pool.maintenance_margin_bps)?;
    require!(
        settlement.equity <= maintenance as i128,
        PerpError::PositionHealthy
    );

    // What equity remains is split in this order: the close fee, the
    // liquidator's reward, then the trader's refund. The close fee comes
    // first so that a trader cannot avoid it by liquidating their own
    // position from a second wallet and collecting both the reward and the
    // refund. Whatever part of either fee the equity cannot cover is
    // forgiven: neither the insurance fund nor the liquidity providers pay it.
    let remaining_equity: u64 = settlement
        .equity
        .max(0)
        .try_into()
        .map_err(|_| PerpError::MathOverflow)?;
    let liquidation_fee = basis_points_of(position_size, pool.liquidation_fee_bps)?;
    let close_fee = basis_points_of(position_size, pool.close_fee_bps)?.min(remaining_equity);
    let equity_after_close_fee = remaining_equity
        .checked_sub(close_fee)
        .ok_or(PerpError::MathOverflow)?;
    let liquidator_payout = liquidation_fee.min(equity_after_close_fee);
    let trader_refund = equity_after_close_fee
        .checked_sub(liquidator_payout)
        .ok_or(PerpError::MathOverflow)?;
    credit_fee(pool, close_fee)?;

    // A position whose equity is below zero lost more than its collateral. The
    // insurance fund pays that deficit as far as it can, and the liquidity
    // providers bear only the rest.
    let deficit: u64 = settlement
        .equity
        .min(0)
        .unsigned_abs()
        .try_into()
        .map_err(|_| PerpError::MathOverflow)?;
    let insurance_payment = deficit.min(pool.insurance_fund);
    pool.insurance_fund = pool
        .insurance_fund
        .checked_sub(insurance_payment)
        .ok_or(PerpError::MathOverflow)?;

    // Everything the position does not pay out as equity stays with the
    // liquidity providers. The close fee is part of that equity: it leaves
    // `liquidity` for the insurance fund and program fees without leaving the
    // vault. Derived from vault conservation: the pool keeps the position's
    // collateral minus whatever is paid out as equity, and the insurance
    // fund's payment toward the deficit moves, inside the vault, from
    // `insurance_fund` to `liquidity`.
    let liquidity_delta = (position_collateral as i128)
        .checked_sub(remaining_equity as i128)
        .ok_or(PerpError::MathOverflow)?
        .checked_add(insurance_payment as i128)
        .ok_or(PerpError::MathOverflow)?;
    let new_liquidity = (pool.liquidity as i128)
        .checked_add(liquidity_delta)
        .ok_or(PerpError::MathOverflow)?;
    require!(new_liquidity >= 0, PerpError::PoolInsolvent);
    pool.liquidity = new_liquidity
        .try_into()
        .map_err(|_| PerpError::MathOverflow)?;

    // The pool signs the CPI below with its own seeds. Copy them out first: a
    // data account holds a live borrow on its buffer, which the runtime
    // rejects when the CPI borrows the same account, so the borrow is
    // released around the CPI and taken back after. Releasing commits the
    // writes above; reacquiring re-reads the account.
    let collateral_mint_key = pool.collateral_mint;
    let oracle_feed_key = pool.oracle_feed;
    let creator_key = pool.authority;
    let pool_id_bytes = pool.pool_id.to_le_bytes();
    let pool_bump = [pool.bump];
    let pool_seeds: &[&[u8]] = &[
        POOL_SEED,
        collateral_mint_key.as_ref(),
        oracle_feed_key.as_ref(),
        creator_key.as_ref(),
        &pool_id_bytes,
        &pool_bump,
    ];
    context.accounts.pool.release_borrow()?;

    if liquidator_payout > 0 {
        transfer_checked(
            CpiContext::<_, 4>::new_with_signer(
                context.accounts.token_program.address(),
                TransferChecked {
                    from: context.accounts.custody_vault.to_cpi_handle_mut(),
                    mint: context.accounts.collateral_mint.to_cpi_handle(),
                    to: context.accounts.liquidator_collateral.to_cpi_handle_mut(),
                    authority: context.accounts.pool.to_cpi_handle(),
                },
                &[pool_seeds],
            ),
            liquidator_payout,
            context.accounts.collateral_mint.decimals(),
        )?;
    }

    if trader_refund > 0 {
        transfer_checked(
            CpiContext::<_, 4>::new_with_signer(
                context.accounts.token_program.address(),
                TransferChecked {
                    from: context.accounts.custody_vault.to_cpi_handle_mut(),
                    mint: context.accounts.collateral_mint.to_cpi_handle(),
                    to: context.accounts.trader_collateral.to_cpi_handle_mut(),
                    authority: context.accounts.pool.to_cpi_handle(),
                },
                &[pool_seeds],
            ),
            trader_refund,
            context.accounts.collateral_mint.decimals(),
        )?;
    }
    context.accounts.pool.reacquire_borrow_mut()?;

    Ok(())
}

#[derive(Accounts)]
pub struct LiquidatePositionAccountConstraints {
    #[account(mut)]
    pub liquidator: Signer,

    /// CHECK: the position owner, validated by `address = position.owner` below.
    /// Receives the position account's rent and any equity refund.
    #[account(mut, address = position.owner)]
    pub owner: UncheckedAccount,

    #[account(
        mut,
        seeds = [
            POOL_SEED,
            pool.collateral_mint.as_ref(),
            pool.oracle_feed.as_ref(),
            pool.authority.as_ref(),
            &pool.pool_id.to_le_bytes(),
        ],
        bump = pool.bump,
        address = position.pool,
    )]
    pub pool: BorshAccount<Pool>,

    #[account(
        mut,
        close = owner,
        seeds = [POSITION_SEED, pool.address().as_ref(), owner.address().as_ref(), position.side.as_seed()],
        bump = position.bump,
    )]
    pub position: BorshAccount<Position>,

    /// CHECK: validated by the `address = pool.oracle_feed` constraint below.
    #[account(address = pool.oracle_feed)]
    pub oracle_feed: UncheckedAccount,

    #[account(address = pool.collateral_mint)]
    pub collateral_mint: InterfaceAccount<Mint>,

    #[account(
        mut,
        seeds = [VAULT_SEED, pool.address().as_ref()],
        bump,
        address = pool.custody_vault,
    )]
    pub custody_vault: InterfaceAccount<TokenAccount>,

    /// Receives whatever equity is left after the liquidator's fee: any token
    /// account for the collateral mint that the position's owner owns.
    ///
    /// It need not be the owner's associated token account. A trader controls
    /// that account and can make it unusable: the Classic Token Program lets
    /// them hand its ownership to another wallet with `SetAuthority`, after
    /// which no account satisfies an associated token account constraint for
    /// them (the address is taken, and the account there belongs to someone
    /// else), and a token issuer can freeze it. If the refund had to go there,
    /// every liquidation of the position would fail on account validation and
    /// nobody could close a losing position. A liquidator can create a token
    /// account owned by the trader at a new address, so the refund reaches
    /// only the trader and liquidation does not depend on an account the
    /// trader controls.
    #[account(
        mut,
        token::mint = collateral_mint,
        token::authority = owner,
        token::token_program = token_program,
    )]
    pub trader_collateral: InterfaceAccount<TokenAccount>,

    #[account(
        init_if_needed,
        payer = liquidator,
        associated_token::mint = collateral_mint,
        associated_token::authority = liquidator,
        associated_token::token_program = token_program,
    )]
    pub liquidator_collateral: InterfaceAccount<TokenAccount>,

    pub token_program: Interface<TokenInterface>,
    pub associated_token_program: Program<AssociatedToken>,
    pub system_program: Program<System>,
}
