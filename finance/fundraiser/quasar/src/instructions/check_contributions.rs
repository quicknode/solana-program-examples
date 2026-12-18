use {
    crate::{error::FundraiserError, state::Fundraiser, transfer_checked::transfer_checked},
    quasar_lang::prelude::*,
    quasar_spl::prelude::*,
};

#[derive(Accounts)]
pub struct CheckContributionsAccountConstraints {
    pub maker: Signer,

    #[account(
        mut,
        seeds(maker, bump = fundraiser.bump()),
        has_one(maker),
        has_one(vault),
        has_one(mint_to_raise)
    )]
    pub fundraiser: Pda<Account<Fundraiser>>,

    #[account(mut)]
    pub vault: InterfaceAccount<TokenAccount>,

    #[account(mut)]
    pub maker_ta: InterfaceAccount<TokenAccount>,

    // Bound to fundraiser.mint_to_raise by has_one above; carries the decimals
    // that transfer_checked validates against the vault and maker_ta.
    pub mint_to_raise: InterfaceAccount<Mint>,

    pub token_program: Program<Token>,
}

/// Pays the vault out to the maker once the target is met, and marks the
/// fundraiser claimed.
///
/// The fundraiser account and the vault stay open: contribution accounts are
/// derived from the fundraiser's address, so the fundraiser must outlive every
/// one of them. Otherwise the maker could initialize a new fundraiser at the
/// same address, and contribution accounts left over from this raise would
/// count as contributions to the new one. `close_contribution` closes them,
/// then `close_fundraiser` closes the fundraiser and the vault.
#[inline(always)]
pub fn handle_check_contributions(
    accounts: &mut CheckContributionsAccountConstraints,
) -> Result<()> {
    require!(
        !accounts.fundraiser.claimed(),
        FundraiserError::FundraiserClaimed
    );

    // Compare the state-tracked total, not the vault balance, so tokens
    // donated directly to the vault cannot trigger an early release.
    require!(
        accounts.fundraiser.current_amount() >= accounts.fundraiser.amount_to_raise(),
        FundraiserError::TargetNotMet
    );

    accounts.fundraiser.set_claimed(true)?;

    // The fundraiser PDA signs with the seeds and bump it stores:
    // ["fundraiser", maker, bump].
    let signer = accounts.fundraiser.signer();

    // Pay the whole vault (including any direct donations) to the maker.
    let vault_amount = accounts.vault.amount();
    let decimals = accounts.mint_to_raise.decimals();
    transfer_checked(
        &accounts.token_program,
        &mut accounts.vault,
        &accounts.mint_to_raise,
        &mut accounts.maker_ta,
        &accounts.fundraiser,
        vault_amount,
        decimals,
    )
    .invoke_signed(&signer)?;
    // The transfer was built by hand, so the vault is checked again before
    // its balance is read.
    accounts.vault.reload()?;

    // Token conservation: the vault was fully paid out.
    require!(
        accounts.vault.amount() == 0,
        FundraiserError::BalanceMismatch
    );

    Ok(())
}
