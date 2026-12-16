use anchor_lang::prelude::*;

use crate::{
    state::{Contribution, Fundraiser},
    FundraiserError,
};

#[derive(Accounts)]
pub struct CloseContributionAccountConstraints<'info> {
    /// Not a signer: the rent goes to the contributor, whoever sends the
    /// transaction. So a maker can close every contribution account and then
    /// the fundraiser without waiting on any contributor.
    ///
    /// CHECK: bound to the contribution account by its seeds, and only paid
    /// rent. Not a SystemAccount: a contributor could assign their own wallet
    /// to another program and keep their contribution account, and so the
    /// fundraiser, open for good.
    #[account(mut)]
    pub contributor: UncheckedAccount<'info>,

    #[account(
        mut,
        constraint = fundraiser.claimed @ FundraiserError::FundraiserNotClaimed,
    )]
    pub fundraiser: Account<'info, Fundraiser>,

    #[account(
        mut,
        seeds = [b"contribution", fundraiser.key().as_ref(), contributor.key().as_ref()],
        bump = contribution.bump,
        close = contributor,
    )]
    pub contribution: Account<'info, Contribution>,
}

/// Closes a contribution account once its fundraiser has been claimed,
/// returning the rent to the contributor.
///
/// `refund` closes contribution accounts on a failed raise. On a successful
/// one the contribution has been paid out to the maker, so the account only
/// holds rent, and `close_fundraiser` cannot run until every one of them is
/// closed. While the fundraiser is unclaimed the contribution can still be
/// refunded, so this handler refuses with `FundraiserNotClaimed`.
pub fn handle_close_contribution(accounts: &mut CloseContributionAccountConstraints) -> Result<()> {
    accounts.fundraiser.open_contributions = accounts
        .fundraiser
        .open_contributions
        .checked_sub(1)
        .ok_or(FundraiserError::MathOverflow)?;

    Ok(())
}
