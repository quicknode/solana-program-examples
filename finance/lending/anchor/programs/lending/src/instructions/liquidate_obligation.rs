use anchor_lang::prelude::*;
use anchor_spl::mint;
use anchor_spl::token;
use anchor_spl::token_interface::{
    close_account, transfer_checked, CloseAccount, Mint, TokenAccount, TokenInterface,
    TransferChecked,
};

use crate::constants::{
    BPS_DENOMINATOR, FIXED_POINT_SCALE, OBLIGATION_SEED, OBLIGATION_SHARE_VAULT_SEED,
};
use crate::errors::LendingError;
use crate::math::{market_value, mul_div_ceil, mul_div_floor, value_to_amount, Rounding};
use crate::state::{Obligation, PriceFeed, Reserve};

/// Repay part of an unhealthy obligation's debt and seize collateral share
/// tokens worth the repayment plus the liquidation bonus.
///
/// The close factor caps how much of the borrow one call may repay; it comes
/// from the repay (borrow) reserve because it is a property of the debt being
/// closed. The liquidation bonus comes from the collateral reserve because it
/// prices the collateral being seized. If the requested repayment would seize
/// more collateral than the obligation holds, the call fails with
/// `LiquidationTooLarge` — silently capping the seizure would make the
/// liquidator pay full price for less collateral.
///
/// A seizure that takes the last share of the collateral reserve removes the
/// deposit entry and closes that reserve's collateral vault. The whole vault
/// balance goes to the liquidator first, so share tokens someone sent straight
/// to the vault cannot keep it open. The vault's rent goes into the obligation
/// account itself, not to the owner's wallet: liquidation then takes no
/// account the borrower controls, so nothing the borrower does to their wallet
/// can make it fail, and the owner can still liquidate their own position. The
/// rent returns to the owner, who paid it, when `close_obligation` closes the
/// obligation with every lamport it holds.
///
/// The two reserves can sit on different token programs (classic Token and
/// Token Extensions), so the repaid debt and the seized collateral each move
/// through their own mint's program: `repay_token_program` and
/// `collateral_token_program`. One token program for both would make a
/// position whose debt and collateral are on different programs impossible to
/// liquidate.
///
/// Self-liquidation (the owner liquidating their own position) is not blocked:
/// it is only possible while unhealthy and is economically pointless, matching
/// how Solend and Kamino behave.
pub fn handle_liquidate_obligation(
    context: &mut Context<LiquidateObligation>,
    liquidity_amount: u64,
) -> Result<()> {
    require!(liquidity_amount > 0, LendingError::ZeroAmount);
    let slot = Clock::get()?.slot;

    context.accounts.obligation.require_refreshed()?;
    context.accounts.repay_reserve.require_refreshed()?;
    context.accounts.collateral_reserve.require_refreshed()?;

    let obligation = &context.accounts.obligation;
    let repay_reserve = &context.accounts.repay_reserve;
    let collateral_reserve = &context.accounts.collateral_reserve;

    require!(
        obligation.borrowed_value > obligation.unhealthy_borrow_value,
        LendingError::ObligationHealthy
    );

    let repay_price = context
        .accounts
        .repay_price_feed
        .price_scaled(slot, repay_reserve.config.max_confidence_bps)?;
    let collateral_price = context
        .accounts
        .collateral_price_feed
        .price_scaled(slot, collateral_reserve.config.max_confidence_bps)?;

    let borrow_index = obligation.find_borrow(*repay_reserve.address())?;
    let collateral_index = obligation.find_collateral(*collateral_reserve.address())?;
    let borrowed_principal = obligation.borrows[borrow_index].borrowed_principal;
    let deposited_shares = obligation.deposits[collateral_index].deposited_shares;

    // How much debt this liquidation repays, capped by the close factor.
    let accumulation_factor = repay_reserve.borrow_accumulation_factor;
    let debt_now = mul_div_ceil(borrowed_principal, accumulation_factor, FIXED_POINT_SCALE)?;
    let debt_now = u64::try_from(debt_now).map_err(|_| LendingError::MathOverflow)?;
    let max_repay = mul_div_floor(
        debt_now as u128,
        repay_reserve.config.close_factor_bps as u128,
        BPS_DENOMINATOR,
    )?;
    let repay =
        liquidity_amount.min(u64::try_from(max_repay).map_err(|_| LendingError::MathOverflow)?);
    require!(repay > 0, LendingError::ZeroAmount);

    // Collateral to seize: value of the repayment plus the bonus, converted into
    // the collateral token and then into share tokens. Every step rounds down,
    // toward the borrower, so the obligation is never over-seized by rounding.
    let repay_value = market_value(
        repay,
        repay_reserve.liquidity_decimals,
        repay_price,
        Rounding::Down,
    )?;
    let bonus_value = mul_div_floor(
        repay_value,
        collateral_reserve.config.liquidation_bonus_bps as u128,
        BPS_DENOMINATOR,
    )?;
    let seize_value = repay_value
        .checked_add(bonus_value)
        .ok_or(LendingError::MathOverflow)?;
    let seize_liquidity = value_to_amount(
        seize_value,
        collateral_reserve.liquidity_decimals,
        collateral_price,
        Rounding::Down,
    )?;
    let seize_shares = mul_div_floor(
        seize_liquidity as u128,
        collateral_reserve.total_shares()?,
        collateral_reserve.total_liquidity()?.max(1),
    )?;
    let seize_shares = u64::try_from(seize_shares).map_err(|_| LendingError::MathOverflow)?;
    require!(seize_shares > 0, LendingError::ZeroAmount);
    require!(
        seize_shares <= deposited_shares,
        LendingError::LiquidationTooLarge
    );

    let scaled_removed = mul_div_floor(repay as u128, FIXED_POINT_SCALE, accumulation_factor)?
        .min(borrowed_principal);

    // Effects: repay side.
    {
        let repay_reserve = &mut context.accounts.repay_reserve;
        repay_reserve.borrowed_principal = repay_reserve
            .borrowed_principal
            .checked_sub(scaled_removed)
            .ok_or(LendingError::MathOverflow)?;
        repay_reserve.available_liquidity = repay_reserve
            .available_liquidity
            .checked_add(repay)
            .ok_or(LendingError::MathOverflow)?;
    }

    // Effects: obligation debt and collateral.
    let (lending_market, owner, obligation_bump, empties_vault) = {
        let obligation = &mut context.accounts.obligation;
        obligation.borrows[borrow_index].borrowed_principal = borrowed_principal
            .checked_sub(scaled_removed)
            .ok_or(LendingError::MathOverflow)?;
        if obligation.borrows[borrow_index].borrowed_principal == 0 {
            obligation.borrows.remove(borrow_index);
        }
        obligation.deposits[collateral_index].deposited_shares = deposited_shares
            .checked_sub(seize_shares)
            .ok_or(LendingError::MathOverflow)?;
        let empties_vault = obligation.deposits[collateral_index].deposited_shares == 0;
        if empties_vault {
            obligation.deposits.remove(collateral_index);
        }
        obligation.stale = true;
        (
            obligation.lending_market,
            obligation.owner,
            obligation.bump,
            empties_vault,
        )
    };
    // Emptying the entry sweeps the vault, donations included, so it can close.
    let seize_transfer = if empties_vault {
        context.accounts.obligation_collateral_vault.amount()
    } else {
        seize_shares
    };

    // Interactions: liquidator repays, then receives the seized share tokens.
    transfer_checked(
        CpiContext::<_, 4>::new(
            context.accounts.repay_token_program.address(),
            TransferChecked {
                from: context.accounts.liquidator_repay_source.to_cpi_handle_mut(),
                mint: context.accounts.repay_liquidity_mint.to_cpi_handle(),
                to: context.accounts.repay_liquidity_vault.to_cpi_handle_mut(),
                authority: context.accounts.liquidator.cpi_handle(),
            },
        ),
        repay,
        context.accounts.repay_reserve.liquidity_decimals,
    )?;

    let bump = [obligation_bump];
    let seeds: [&[u8]; 4] = [
        OBLIGATION_SEED,
        lending_market.as_ref(),
        owner.as_ref(),
        &bump,
    ];
    // `obligation` signs this CPI. It is a data account holding a live borrow on
    // its buffer, which the runtime would reject when the CPI borrows the same
    // account, so hand the borrow back across the call. `release_borrow`
    // flushes the pending writes, and `reacquire_borrow_mut` re-reads them.
    context.accounts.obligation.release_borrow()?;
    transfer_checked(
        CpiContext::<_, 4>::new_with_signer(
            context.accounts.collateral_token_program.address(),
            TransferChecked {
                from: context
                    .accounts
                    .obligation_collateral_vault
                    .to_cpi_handle_mut(),
                mint: context.accounts.collateral_share_mint.to_cpi_handle(),
                to: context
                    .accounts
                    .liquidator_collateral_dest
                    .to_cpi_handle_mut(),
                authority: context.accounts.obligation.cpi_handle(),
            },
            &[&seeds],
        ),
        seize_transfer,
        context.accounts.collateral_share_mint.decimals(),
    )?;
    if empties_vault {
        // The obligation is both the vault's authority and the rent's
        // destination, so the two handles come from separate copies of its
        // view rather than two borrows of the same field.
        let mut destination_view = *context.accounts.obligation.account();
        let authority_view = *context.accounts.obligation.account();
        close_account(CpiContext::<_, 3>::new_with_signer(
            context.accounts.collateral_token_program.address(),
            CloseAccount {
                account: context
                    .accounts
                    .obligation_collateral_vault
                    .to_cpi_handle_mut(),
                destination: CpiHandleMut::writable(&mut destination_view),
                authority: CpiHandle::readonly(&authority_view),
            },
            &[&seeds],
        ))?;
    }
    context.accounts.obligation.reacquire_borrow_mut()?;

    Ok(())
}

#[derive(Accounts)]
pub struct LiquidateObligation {
    #[account(mut)]
    pub obligation: BorshAccount<Obligation>,

    pub liquidator: Signer,

    #[account(
        mut,
        constraint = repay_reserve.lending_market == obligation.lending_market @ LendingError::MarketMismatch,
    )]
    pub repay_reserve: BorshAccount<Reserve>,

    #[account(
        constraint = collateral_reserve.lending_market == obligation.lending_market @ LendingError::MarketMismatch,
    )]
    pub collateral_reserve: BorshAccount<Reserve>,

    #[account(address = repay_reserve.price_feed)]
    pub repay_price_feed: BorshAccount<PriceFeed>,

    #[account(address = collateral_reserve.price_feed)]
    pub collateral_price_feed: BorshAccount<PriceFeed>,

    #[account(
        address = repay_reserve.liquidity_mint,
        mint::token_program = repay_token_program,
    )]
    pub repay_liquidity_mint: InterfaceAccount<Mint>,

    #[account(
        address = collateral_reserve.share_mint,
        mint::token_program = collateral_token_program,
    )]
    pub collateral_share_mint: InterfaceAccount<Mint>,

    #[account(mut, address = repay_reserve.liquidity_vault)]
    pub repay_liquidity_vault: InterfaceAccount<TokenAccount>,

    #[account(
        mut,
        seeds = [OBLIGATION_SHARE_VAULT_SEED, collateral_reserve.address().as_ref(), obligation.address().as_ref()],
        bump,
        token::mint = collateral_share_mint,
        token::authority = obligation,
        token::token_program = collateral_token_program,
    )]
    pub obligation_collateral_vault: InterfaceAccount<TokenAccount>,

    #[account(mut)]
    pub liquidator_repay_source: InterfaceAccount<TokenAccount>,

    #[account(mut)]
    pub liquidator_collateral_dest: InterfaceAccount<TokenAccount>,

    /// The repay reserve's token program, which owns its liquidity mint.
    pub repay_token_program: Interface<TokenInterface>,

    /// The collateral reserve's token program, which owns its share mint and
    /// the obligation's share vault.
    pub collateral_token_program: Interface<TokenInterface>,
}
