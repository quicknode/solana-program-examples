use anchor_lang::prelude::*;
use anchor_spl::token_interface::{
    transfer_checked, Mint, TokenAccount, TokenInterface, TransferChecked,
};

use crate::constants::FIXED_POINT_SCALE;
use crate::errors::LendingError;
use crate::math::{market_value, mul_div_ceil, Rounding};
use crate::state::{reserve_signer_seeds, Obligation, PriceFeed, Reserve};

/// Borrow liquidity against the obligation's collateral. The new debt's value
/// (rounded up) plus the existing debt must stay within the obligation's
/// allowed-borrow value. The borrowed amount is recorded as scaled principal at
/// the reserve's current index (rounded up) so it accrues interest going forward.
pub fn handle_borrow_obligation_liquidity(
    context: &mut Context<BorrowObligationLiquidity>,
    liquidity_amount: u64,
) -> Result<()> {
    require!(liquidity_amount > 0, LendingError::ZeroAmount);
    let slot = Clock::get()?.slot;
    let reserve_key = *context.accounts.reserve.address();

    context.accounts.obligation.require_refreshed()?;
    context.accounts.reserve.require_refreshed()?;
    // `liquidate_obligation` takes the repay reserve and the collateral reserve
    // as two accounts, so a reserve on both sides of one obligation could not
    // be liquidated against itself.
    require!(
        !context.accounts.obligation.has_collateral_in(reserve_key),
        LendingError::ReserveIsBothCollateralAndBorrow
    );

    let decimals = context.accounts.reserve.liquidity_decimals;
    let max_confidence_bps = context.accounts.reserve.config.max_confidence_bps;
    let price_scaled = context
        .accounts
        .price_feed
        .price_scaled(slot, max_confidence_bps)?;
    let borrow_value = market_value(liquidity_amount, decimals, price_scaled, Rounding::Up)?;

    let projected_borrowed_value = context
        .accounts
        .obligation
        .borrowed_value
        .checked_add(borrow_value)
        .ok_or(LendingError::MathOverflow)?;
    require!(
        projected_borrowed_value <= context.accounts.obligation.allowed_borrow_value,
        LendingError::BorrowTooLarge
    );
    require!(
        liquidity_amount <= context.accounts.reserve.available_liquidity,
        LendingError::InsufficientReserveLiquidity
    );

    let scaled_added = mul_div_ceil(
        liquidity_amount as u128,
        FIXED_POINT_SCALE,
        context.accounts.reserve.borrow_accumulation_factor,
    )?;

    {
        let reserve = &mut context.accounts.reserve;
        reserve.borrowed_principal = reserve
            .borrowed_principal
            .checked_add(scaled_added)
            .ok_or(LendingError::MathOverflow)?;
        reserve.available_liquidity = reserve
            .available_liquidity
            .checked_sub(liquidity_amount)
            .ok_or(LendingError::MathOverflow)?;
    }

    {
        let obligation = &mut context.accounts.obligation;
        let index = obligation.upsert_borrow(reserve_key)?;
        obligation.borrows[index].borrowed_principal = obligation.borrows[index]
            .borrowed_principal
            .checked_add(scaled_added)
            .ok_or(LendingError::MathOverflow)?;
        obligation.stale = true;
    }

    // Copy the seed inputs out: `release_borrow` below needs `&mut reserve`.
    let reserve = &context.accounts.reserve;
    let bump = [reserve.bump];
    let lending_market = reserve.lending_market;
    let liquidity_mint = reserve.liquidity_mint;
    let seeds = reserve_signer_seeds(&lending_market, &liquidity_mint, &bump);
    // `reserve` signs this CPI. It is a data account holding a live borrow on
    // its buffer, which the runtime would reject when the CPI borrows the same
    // account, so hand the borrow back across the call. `release_borrow`
    // flushes the pending writes, and `reacquire_borrow_mut` re-reads them.
    context.accounts.reserve.release_borrow()?;
    transfer_checked(
        CpiContext::<_, 4>::new_with_signer(
            context.accounts.token_program.address(),
            TransferChecked {
                from: context.accounts.liquidity_vault.cpi_handle_mut(),
                mint: context.accounts.liquidity_mint.cpi_handle(),
                to: context.accounts.user_liquidity.cpi_handle_mut(),
                authority: context.accounts.reserve.cpi_handle(),
            },
            &[&seeds],
        ),
        liquidity_amount,
        decimals,
    )?;
    context.accounts.reserve.reacquire_borrow_mut()?;

    Ok(())
}

#[derive(Accounts)]
pub struct BorrowObligationLiquidity {
    #[account(mut)]
    pub obligation: BorshAccount<Obligation>,

    #[account(address = obligation.owner)]
    pub owner: Signer,

    #[account(
        mut,
        constraint = reserve.lending_market == obligation.lending_market @ LendingError::MarketMismatch,
    )]
    pub reserve: BorshAccount<Reserve>,

    #[account(address = reserve.price_feed)]
    pub price_feed: BorshAccount<PriceFeed>,

    #[account(address = reserve.liquidity_mint)]
    pub liquidity_mint: InterfaceAccount<Mint>,

    #[account(mut, address = reserve.liquidity_vault)]
    pub liquidity_vault: InterfaceAccount<TokenAccount>,

    #[account(mut)]
    pub user_liquidity: InterfaceAccount<TokenAccount>,

    pub token_program: Interface<TokenInterface>,
}
