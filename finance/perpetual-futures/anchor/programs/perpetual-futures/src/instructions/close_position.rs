use anchor_lang::prelude::*;
use anchor_spl::{
    associated_token::AssociatedToken,
    token_interface::{transfer_checked, Mint, TokenAccount, TokenInterface, TransferChecked},
};

use crate::constants::{POOL_SEED, POSITION_SEED, VAULT_SEED};
use crate::errors::PerpError;
use crate::instructions::shared::{
    apply_haircut, basis_points_of, credit_fee, haircut_ratio, position_funding, position_pnl,
    refresh_price_and_funding_within_band, settle_position,
};
use crate::state::{Pool, Position};

pub fn handle_close_position(
    context: &mut Context<ClosePositionAccountConstraints>,
    minimum_payout: u64,
) -> Result<()> {
    let pool = &mut context.accounts.pool;
    let price = refresh_price_and_funding_within_band(pool, &context.accounts.oracle_feed)?;

    // Net profit/loss against funding first. What the pool owes the position on
    // net (`profit_and_loss - funding > 0`) is junior and is paid out of
    // liquidity and the insurance fund up to the haircut ratio `h`. What the
    // position owes the pool on net (`profit_and_loss - funding <= 0`) is
    // senior and settles in full against its collateral. Netting before
    // applying the haircut ensures a position that loses on price while owed
    // funding, or profits on price while owing funding, is never haircut on
    // one leg while charged in full on the other, which would make a healthy
    // position uncloseable while liquidation still considers it healthy.
    let position = &context.accounts.position;
    let position_size = position.size;
    let position_collateral = position.collateral;
    let entry_slot = position.entry_slot;
    let profit_and_loss = position_pnl(position.side, position.size, position.entry_price, price)?;
    let funding = position_funding(
        position.side,
        position.size,
        position.entry_funding,
        pool.cumulative_funding,
    )?;
    let net_pnl = profit_and_loss
        .checked_sub(funding)
        .ok_or(PerpError::MathOverflow)?;
    let junior_claim = net_pnl.max(0);
    let senior_charges = net_pnl
        .min(0)
        .checked_neg()
        .ok_or(PerpError::MathOverflow)?;

    // The haircut is computed while this position is still in the per-side
    // accumulators, so its own profit counts toward the liability and it is
    // paid the same fraction as any other winner closing at this price. Its
    // own claim is passed too: if open losers offset its profit in the
    // aggregate, or the pool also owes it funding, the haircut is sized
    // against that claim, so the payment is at most the backing and the close
    // is never refused for lack of it.
    let haircut = haircut_ratio(pool, price, junior_claim)?;

    // Removes the position from the pool's aggregates. Its profit/loss and
    // funding are the figures computed above.
    settle_position(pool, position, price)?;
    let close_fee = basis_points_of(position_size, pool.close_fee_bps)?;

    // A profit is paid only once the position has been open for the pool's
    // warm-up, and then only the haircut fraction of the claim. A loss settles
    // in full, at any time.
    if profit_and_loss > 0 {
        let matured_at = entry_slot
            .checked_add(pool.profit_warmup_slots)
            .ok_or(PerpError::MathOverflow)?;
        require!(
            Clock::get()?.slot >= matured_at,
            PerpError::ProfitNotMatured
        );
    }
    let paid_claim = apply_haircut(junior_claim, haircut)?;
    let equity = (position_collateral as i128)
        .checked_add(paid_claim)
        .ok_or(PerpError::MathOverflow)?
        .checked_sub(senior_charges)
        .ok_or(PerpError::MathOverflow)?;

    // The trader receives their equity minus the close fee. A non-positive
    // payout means the position is underwater and must go through liquidation,
    // not a voluntary close.
    let payout = equity
        .checked_sub(close_fee as i128)
        .ok_or(PerpError::MathOverflow)?;
    require!(payout > 0, PerpError::PositionNotHealthy);
    let payout: u64 = payout.try_into().map_err(|_| PerpError::MathOverflow)?;
    require!(payout >= minimum_payout, PerpError::SlippageExceeded);

    // Liquidity providers are the counterparty: they pay the haircut part of
    // the trader's net claim, and receive the trader's net charge in full. The
    // part of a claim the haircut withholds stays in `liquidity`. A payment
    // larger than `liquidity` takes the rest from the insurance fund, which the
    // haircut counted as backing. The haircut keeps the payment within both;
    // `PoolInsolvent` remains as a defensive check.
    let liquidity_delta = senior_charges
        .checked_sub(paid_claim)
        .ok_or(PerpError::MathOverflow)?;
    let new_liquidity = (pool.liquidity as i128)
        .checked_add(liquidity_delta)
        .ok_or(PerpError::MathOverflow)?;
    if new_liquidity < 0 {
        let shortfall: u64 = new_liquidity
            .unsigned_abs()
            .try_into()
            .map_err(|_| PerpError::MathOverflow)?;
        pool.insurance_fund = pool
            .insurance_fund
            .checked_sub(shortfall)
            .ok_or(PerpError::PoolInsolvent)?;
        pool.liquidity = 0;
    } else {
        pool.liquidity = new_liquidity
            .try_into()
            .map_err(|_| PerpError::MathOverflow)?;
    }
    credit_fee(pool, close_fee)?;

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
        payout,
        context.accounts.collateral_mint.decimals(),
    )?;
    context.accounts.pool.reacquire_borrow_mut()?;

    Ok(())
}

#[derive(Accounts)]
pub struct ClosePositionAccountConstraints {
    #[account(mut, address = position.owner)]
    pub owner: Signer,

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

    #[account(
        mut,
        associated_token::mint = collateral_mint,
        associated_token::authority = owner,
        associated_token::token_program = token_program,
    )]
    pub trader_collateral: InterfaceAccount<TokenAccount>,

    pub token_program: Interface<TokenInterface>,
    pub associated_token_program: Program<AssociatedToken>,
    pub system_program: Program<System>,
}
