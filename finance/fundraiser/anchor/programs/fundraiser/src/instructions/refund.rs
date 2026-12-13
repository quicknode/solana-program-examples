use anchor_lang::prelude::*;
use anchor_spl::token;
use anchor_spl::token_interface::{
    transfer_checked, Mint, TokenAccount, TokenInterface, TransferChecked,
};

use crate::{
    state::{Contribution, Fundraiser},
    FundraiserError, SECONDS_TO_DAYS,
};

#[derive(Accounts)]
pub struct RefundAccountConstraints {
    /// Not a signer: the tokens go to the contributor's token account and the
    /// rent to the contributor, whoever sends the transaction. So a maker can
    /// refund every contributor and close a failed fundraiser without waiting
    /// on any of them.
    ///
    /// CHECK: bound to the contribution account by its seeds, and only paid
    /// rent. Not a SystemAccount: a contributor could assign their own wallet
    /// to another program and make their refund, and so the fundraiser's
    /// close, fail for good.
    #[account(mut)]
    pub contributor: UncheckedAccount,

    #[account(address = fundraiser.mint_to_raise)]
    pub mint_to_raise: InterfaceAccount<Mint>,

    /// Derived from the maker stored on the fundraiser, as in `contribute`,
    /// so `refund` takes no maker account. Taking the maker's wallet as a
    /// `SystemAccount` would require it to be owned by the System Program, and
    /// the maker can give it another owner with a System Program `Assign`,
    /// which would block every refund.
    #[account(
        mut,
        seeds = [b"fundraiser", fundraiser.maker.as_ref()],
        bump = fundraiser.bump,
    )]
    pub fundraiser: BorshAccount<Fundraiser>,

    #[account(
        mut,
        seeds = [b"contribution", fundraiser.address().as_ref(), contributor.address().as_ref()],
        bump = contribution.bump,
        close = contributor,
    )]
    pub contribution: BorshAccount<Contribution>,

    /// Any token account the contributor holds for the raised mint, not only
    /// their associated token account. Under the classic Token program the
    /// owner of an associated token account can hand it to another key with
    /// SetAuthority, and nobody could then create a correct account at that
    /// address; a sender can instead open a token account for the contributor
    /// in the same transaction.
    #[account(
        mut,
        token::mint = mint_to_raise,
        token::authority = contributor,
        token::token_program = token_program,
    )]
    pub contributor_ata: InterfaceAccount<TokenAccount>,

    #[account(
        mut,
        associated_token::mint = mint_to_raise,
        associated_token::authority = fundraiser,
        associated_token::token_program = token_program,
    )]
    pub vault: InterfaceAccount<TokenAccount>,

    pub token_program: Interface<TokenInterface>,

    pub system_program: Program<System>,
}

pub fn handle_refund(accounts: &mut RefundAccountConstraints) -> Result<()> {
    // Refunds are allowed only after the fundraiser has ended:
    // elapsed_days >= duration.
    let current_time = Clock::get()?.unix_timestamp;
    let elapsed_days = current_time
        .checked_sub(accounts.fundraiser.time_started)
        .ok_or(FundraiserError::MathOverflow)?
        .checked_div(SECONDS_TO_DAYS)
        .ok_or(FundraiserError::MathOverflow)?;
    require!(
        elapsed_days >= accounts.fundraiser.duration as i64,
        FundraiserError::FundraiserNotEnded
    );

    // Refunds are allowed only when the target was not met. Compare the
    // state-tracked total, not the vault balance, so tokens donated directly
    // to the vault cannot block refunds.
    require!(
        accounts.fundraiser.current_amount < accounts.fundraiser.amount_to_raise,
        FundraiserError::TargetMet
    );

    let refund_amount = accounts.contribution.amount;
    accounts.fundraiser.current_amount = accounts
        .fundraiser
        .current_amount
        .checked_sub(refund_amount)
        .ok_or(FundraiserError::MathOverflow)?;
    accounts.contribution.amount = 0;
    accounts.fundraiser.open_contributions = accounts
        .fundraiser
        .open_contributions
        .checked_sub(1)
        .ok_or(FundraiserError::MathOverflow)?;

    // Read these before the fundraiser releases its borrow below.
    let maker_address = accounts.fundraiser.maker;
    let mint_decimals = accounts.mint_to_raise.decimals();
    let fundraiser_bump = accounts.fundraiser.bump;

    // `fundraiser` signs the transfer. It is a data account holding a live
    // borrow on its buffer, so release it across the CPI and take it back after.
    accounts.fundraiser.release_borrow()?;
    let fundraiser_view = *accounts.fundraiser.account();

    // Transfer the funds from the vault back to the contributor. The vault is
    // owned by the fundraiser PDA, so the CPI is signed with its seeds.
    let cpi_accounts = TransferChecked {
        from: accounts.vault.cpi_handle_mut(),
        mint: accounts.mint_to_raise.cpi_handle(),
        to: accounts.contributor_ata.cpi_handle_mut(),
        authority: CpiHandle::readonly(&fundraiser_view),
    };
    let signer_seeds: [&[&[u8]]; 1] = [&[
        b"fundraiser".as_ref(),
        maker_address.as_ref(),
        &[fundraiser_bump],
    ]];
    let cpi_context = CpiContext::<_, 4>::new_with_signer(
        accounts.token_program.address(),
        cpi_accounts,
        &signer_seeds,
    );
    transfer_checked(cpi_context, refund_amount, mint_decimals)?;

    // Take the borrow back before the derive's exit path touches it again.
    accounts.fundraiser.reacquire_borrow_mut()?;

    Ok(())
}
