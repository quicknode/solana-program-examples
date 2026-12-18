use {
    crate::{
        error::FundraiserError,
        state::{Contribution, Fundraiser, fundraiser_deadline, one_major_unit},
        transfer_checked::transfer_checked,
    },
    quasar_lang::prelude::*,
    quasar_spl::prelude::*,
};

#[derive(Accounts)]
pub struct ContributeAccountConstraints {
    #[account(mut)]
    pub contributor: Signer,

    pub maker: UncheckedAccount,

    #[account(
        mut,
        seeds(maker, bump = fundraiser.bump()),
        has_one(maker),
        has_one(vault),
        has_one(mint_to_raise)
    )]
    pub fundraiser: Pda<Account<Fundraiser>>,

    #[account(
        init(payer = contributor, idempotent),
        seeds(fundraiser, contributor)
    )]
    pub contribution: Pda<Account<Contribution>>,

    #[account(mut)]
    pub contributor_ta: InterfaceAccount<TokenAccount>,

    #[account(mut)]
    pub vault: InterfaceAccount<TokenAccount>,

    // Bound to fundraiser.mint_to_raise by has_one above; carries the decimals
    // that transfer_checked validates against contributor_ta and vault.
    pub mint_to_raise: InterfaceAccount<Mint>,

    pub token_program: Program<Token>,

    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
pub fn handle_contribute(accounts: &mut ContributeAccountConstraints, amount: u64) -> Result<()> {
    // The minimum contribution is one major unit, which is 10^decimals minor
    // units.
    require!(
        amount >= one_major_unit(accounts.mint_to_raise.decimals())?,
        FundraiserError::ContributionTooSmall
    );

    // A claimed fundraiser has paid its vault out to the maker, so a later
    // contribution would go to the maker with no refund path.
    require!(
        !accounts.fundraiser.claimed(),
        FundraiserError::FundraiserClaimed
    );

    // Contributions are allowed while now < start + duration.
    let now = Clock::get()?.unix_timestamp;
    let deadline = fundraiser_deadline(
        accounts.fundraiser.time_started(),
        accounts.fundraiser.duration(),
    )?;
    require!(now < deadline, FundraiserError::FundraiserEnded);

    let current_amount = accounts.fundraiser.current_amount();
    accounts.fundraiser.set_current_amount(
        current_amount
            .checked_add(amount)
            .ok_or(FundraiserError::MathOverflow)?,
    )?;

    let contributed_so_far = accounts.contribution.amount();
    accounts.contribution.set_amount(
        contributed_so_far
            .checked_add(amount)
            .ok_or(FundraiserError::MathOverflow)?,
    )?;

    // `init(idempotent)` creates the contribution account zeroed and reuses it
    // on later contributions. Every contribution is at least one major unit, so a recorded
    // amount of zero means the account was created by this instruction: save
    // its bump and count it against the fundraiser.
    if contributed_so_far == 0 {
        let bump = accounts.contribution.bump();
        accounts.contribution.set_bump(bump)?;
        let open_contributions = accounts.fundraiser.open_contributions();
        accounts.fundraiser.set_open_contributions(
            open_contributions
                .checked_add(1)
                .ok_or(FundraiserError::MathOverflow)?,
        )?;
    }

    let vault_balance_before = accounts.vault.amount();
    let decimals = accounts.mint_to_raise.decimals();

    transfer_checked(
        &accounts.token_program,
        &mut accounts.contributor_ta,
        &accounts.mint_to_raise,
        &mut accounts.vault,
        &accounts.contributor,
        amount,
        decimals,
    )
    .invoke()?;
    // The transfer was built by hand, so the vault is checked again before
    // its balance is read.
    accounts.vault.reload()?;

    // Token conservation: the vault gained exactly the contributed amount.
    let expected_vault_balance = vault_balance_before
        .checked_add(amount)
        .ok_or(FundraiserError::MathOverflow)?;
    require!(
        accounts.vault.amount() == expected_vault_balance,
        FundraiserError::BalanceMismatch
    );

    Ok(())
}
