use anchor_lang::prelude::*;
use anchor_spl::token_interface::{
    transfer_checked, Mint, TokenAccount, TokenInterface, TransferChecked,
};

use crate::constants::MARKET_SEED;
use crate::errors::OptionsError;
use crate::state::Market;

/// The custody invariant, asserted after the math in every handler that moves
/// tokens: each vault covers what the market owes. `underlying_after` and
/// `quote_after` are the vault balances the handler's transfers will leave
/// behind, computed from the balances read before any CPI ran.
pub fn check_custody(market: &Market, underlying_after: u64, quote_after: u64) -> Result<()> {
    require!(
        underlying_after >= market.underlying_owed,
        OptionsError::CustodyInvariantViolated
    );
    let quote_owed = market
        .quote_owed
        .checked_add(market.fees_owed)
        .ok_or(OptionsError::MathOverflow)?;
    require!(
        quote_after >= quote_owed,
        OptionsError::CustodyInvariantViolated
    );
    Ok(())
}

/// A signer-authorized transfer into one of the vaults, or from one party to
/// another (the premium goes straight from buyer to writer).
pub fn transfer_from_signer(
    token_program: &Interface<TokenInterface>,
    from: &mut InterfaceAccount<TokenAccount>,
    mint: &InterfaceAccount<Mint>,
    to: &mut InterfaceAccount<TokenAccount>,
    signer: &Signer,
    amount: u64,
) -> Result<()> {
    transfer_checked(
        CpiContext::<_, 4>::new(
            token_program.address(),
            TransferChecked {
                from: from.to_cpi_handle_mut(),
                mint: mint.to_cpi_handle(),
                to: to.to_cpi_handle_mut(),
                authority: signer.cpi_handle(),
            },
        ),
        amount,
        mint.decimals(),
    )
}

/// A transfer out of a vault, signed by the market account, which is the
/// token authority of both vaults. Takes the market mutably: it is a data
/// account, so it holds a live borrow on its buffer, and the runtime rejects
/// a CPI that borrows it again. The borrow is released around the CPI and
/// taken back afterwards so the derive's exit path can still serialize it.
/// The caller must have finished mutating the market (it has: effects come
/// before CPIs).
pub fn transfer_from_vault(
    token_program: &Interface<TokenInterface>,
    vault: &mut InterfaceAccount<TokenAccount>,
    mint: &InterfaceAccount<Mint>,
    to: &mut InterfaceAccount<TokenAccount>,
    market: &mut BorshAccount<Market>,
    amount: u64,
) -> Result<()> {
    let underlying_mint = market.underlying_mint;
    let quote_mint = market.quote_mint;
    let admin = market.admin;
    let market_id = market.market_id.to_le_bytes();
    let bump = [market.bump];
    let market_seeds: &[&[u8]] = &[
        MARKET_SEED,
        underlying_mint.as_ref(),
        quote_mint.as_ref(),
        admin.as_ref(),
        &market_id,
        &bump,
    ];

    market.release_borrow()?;
    let market_view = *market.account();
    transfer_checked(
        CpiContext::<_, 4>::new_with_signer(
            token_program.address(),
            TransferChecked {
                from: vault.to_cpi_handle_mut(),
                mint: mint.to_cpi_handle(),
                to: to.to_cpi_handle_mut(),
                authority: CpiHandle::readonly(&market_view),
            },
            &[market_seeds],
        ),
        amount,
        mint.decimals(),
    )?;
    market.reacquire_borrow_mut()
}
