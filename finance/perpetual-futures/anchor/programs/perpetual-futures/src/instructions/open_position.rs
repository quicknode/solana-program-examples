use anchor_lang::prelude::*;
use anchor_spl::{
    associated_token::AssociatedToken,
    token_interface::{transfer_checked, Mint, TokenAccount, TokenInterface, TransferChecked},
};

use crate::constants::{BASIS_POINTS_DENOMINATOR, POOL_SEED, POSITION_SEED, VAULT_SEED};
use crate::errors::PerpError;
use crate::instructions::shared::{
    basis_points_of, credit_fee, refresh_price_and_funding_within_band, scale_size,
};
use crate::state::{Pool, Position, Side};

pub fn handle_open_position(
    context: &mut Context<OpenPositionAccountConstraints>,
    side: Side,
    collateral_amount: u64,
    size: u64,
    acceptable_price: u64,
) -> Result<()> {
    require!(collateral_amount > 0 && size > 0, PerpError::ZeroAmount);

    let pool = &mut context.accounts.pool;
    let price = refresh_price_and_funding_within_band(pool, &context.accounts.oracle_feed)?;

    // Slippage: a long must not fill above the caller's limit, a short not
    // below it. `0` opts out.
    if acceptable_price != 0 {
        let acceptable = match side {
            Side::Long => price <= acceptable_price,
            Side::Short => price >= acceptable_price,
        };
        require!(acceptable, PerpError::SlippageExceeded);
    }

    // The open fee is taken out of the posted collateral; the rest backs the
    // position, and the initial margin is measured against this net collateral.
    let open_fee = basis_points_of(size, pool.open_fee_bps)?;
    let net_collateral = collateral_amount
        .checked_sub(open_fee)
        .ok_or(PerpError::InsufficientCollateral)?;
    require!(net_collateral > 0, PerpError::ZeroAmount);

    // Initial margin: net collateral must be at least `initial_margin_bps` of
    // the notional size, compared as `net_collateral * 10_000 >= size * bps`
    // so nothing is rounded. `initialize_pool` keeps the initial margin above
    // the maintenance margin, so a position that passes this check opens with
    // equity above the liquidation threshold.
    let collateral_scaled = (net_collateral as u128)
        .checked_mul(BASIS_POINTS_DENOMINATOR as u128)
        .ok_or(PerpError::MathOverflow)?;
    let required_scaled = (size as u128)
        .checked_mul(pool.initial_margin_bps as u128)
        .ok_or(PerpError::MathOverflow)?;
    require!(
        collateral_scaled >= required_scaled,
        PerpError::InitialMarginNotMet
    );

    // Nothing is set aside to back this position's profit, and the pool's
    // liquidity does not limit its size: `close_position` pays each winner the
    // fraction of their profit the pool can back (see `haircut_ratio`).
    let size_scaled = scale_size(size, price)?;

    // Effects: record the position and the pool's new aggregates before moving
    // any tokens.
    let position = &mut context.accounts.position;
    position.owner = *context.accounts.owner.address();
    position.pool = *pool.address();
    position.side = side;
    position.collateral = net_collateral;
    position.size = size;
    position.entry_price = price;
    position.size_scaled = size_scaled;
    position.entry_funding = pool.cumulative_funding;
    position.entry_slot = Clock::get()?.slot;
    position.bump = context.bumps.position;

    pool.total_collateral = pool
        .total_collateral
        .checked_add(net_collateral)
        .ok_or(PerpError::MathOverflow)?;
    credit_fee(pool, open_fee)?;

    // A new position contributes zero accrued funding at the current index.
    let entry_funding_weight = (size as i128)
        .checked_mul(pool.cumulative_funding)
        .ok_or(PerpError::MathOverflow)?;
    match side {
        Side::Long => {
            pool.long_size = pool
                .long_size
                .checked_add(size as u128)
                .ok_or(PerpError::MathOverflow)?;
            pool.long_size_scaled = pool
                .long_size_scaled
                .checked_add(size_scaled)
                .ok_or(PerpError::MathOverflow)?;
            pool.net_entry_funding = pool
                .net_entry_funding
                .checked_add(entry_funding_weight)
                .ok_or(PerpError::MathOverflow)?;
        }
        Side::Short => {
            pool.short_size = pool
                .short_size
                .checked_add(size as u128)
                .ok_or(PerpError::MathOverflow)?;
            pool.short_size_scaled = pool
                .short_size_scaled
                .checked_add(size_scaled)
                .ok_or(PerpError::MathOverflow)?;
            pool.net_entry_funding = pool
                .net_entry_funding
                .checked_sub(entry_funding_weight)
                .ok_or(PerpError::MathOverflow)?;
        }
    }

    transfer_checked(
        CpiContext::<_, 4>::new(
            context.accounts.token_program.address(),
            TransferChecked {
                from: context.accounts.trader_collateral.to_cpi_handle_mut(),
                mint: context.accounts.collateral_mint.to_cpi_handle(),
                to: context.accounts.custody_vault.to_cpi_handle_mut(),
                authority: context.accounts.owner.cpi_handle(),
            },
        ),
        collateral_amount,
        context.accounts.collateral_mint.decimals(),
    )?;

    Ok(())
}

#[derive(Accounts)]
// The leading underscore is for rustc: `#[derive(Accounts)]` expands
// `_side` into a path that never reads it, so the plain name warns as
// unused. The `seeds` expression below is the real use.
#[instruction(_side: Side)]
pub struct OpenPositionAccountConstraints {
    #[account(mut)]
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
    )]
    pub pool: BorshAccount<Pool>,

    #[account(
        init,
        payer = owner,
        space = Position::DISCRIMINATOR.len() + Position::INIT_SPACE,
        seeds = [POSITION_SEED, pool.address().as_ref(), owner.address().as_ref(), _side.as_seed()],
        bump,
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
