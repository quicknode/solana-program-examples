use {
    crate::{
        error::FundraiserError,
        state::{Contribution, Fundraiser, fundraiser_deadline},
        transfer_checked::transfer_checked,
    },
    quasar_lang::prelude::*,
    quasar_spl::prelude::*,
};

#[derive(Accounts)]
pub struct RefundAccountConstraints {
    /// Not a signer: the tokens go to the contributor's token account and the
    /// rent to the contributor, whoever sends the transaction. So a maker can
    /// refund every contributor and close a failed fundraiser without waiting
    /// on any of them.
    #[account(mut)]
    pub contributor: SystemAccount,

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
        mut,
        seeds(fundraiser, contributor, bump = contribution.bump()),
        close(to = contributor)
    )]
    pub contribution: Pda<Account<Contribution>>,

    // Bound to the contributor: since anyone may send a refund, the tokens
    // must go to a token account the contributor owns, in the raised mint.
    #[account(mut, token(mint = mint_to_raise, authority = contributor))]
    pub contributor_ta: InterfaceAccount<TokenAccount>,

    #[account(mut)]
    pub vault: InterfaceAccount<TokenAccount>,

    // Bound to fundraiser.mint_to_raise by has_one above; carries the decimals
    // that transfer_checked validates against the vault and contributor_ta.
    pub mint_to_raise: InterfaceAccount<Mint>,

    pub token_program: Program<Token>,
}

#[inline(always)]
pub fn handle_refund(accounts: &mut RefundAccountConstraints) -> Result<()> {
    // Refunds are allowed only after the deadline (now >= start + duration).
    let now = Clock::get()?.unix_timestamp;
    let deadline = fundraiser_deadline(
        accounts.fundraiser.time_started(),
        accounts.fundraiser.duration(),
    )?;
    require!(now >= deadline, FundraiserError::FundraiserNotEnded);

    // Refunds are allowed only when the target was not met. A successful
    // fundraiser pays out to the maker via check_contributions instead.
    let current_amount = accounts.fundraiser.current_amount();
    require!(
        current_amount < accounts.fundraiser.amount_to_raise(),
        FundraiserError::TargetMet
    );

    let refund_amount = accounts.contribution.amount();

    accounts.fundraiser.set_current_amount(
        current_amount
            .checked_sub(refund_amount)
            .ok_or(FundraiserError::MathOverflow)?,
    )?;
    accounts.contribution.set_amount(0)?;
    let open_contributions = accounts.fundraiser.open_contributions();
    accounts.fundraiser.set_open_contributions(
        open_contributions
            .checked_sub(1)
            .ok_or(FundraiserError::MathOverflow)?,
    )?;

    // The fundraiser PDA signs with the seeds and bump it stores:
    // ["fundraiser", maker, bump].
    let signer = accounts.fundraiser.signer();

    let vault_balance_before = accounts.vault.amount();
    let decimals = accounts.mint_to_raise.decimals();

    transfer_checked(
        &accounts.token_program,
        &mut accounts.vault,
        &accounts.mint_to_raise,
        &mut accounts.contributor_ta,
        &accounts.fundraiser,
        refund_amount,
        decimals,
    )
    .invoke_signed(&signer)?;
    // The transfer was built by hand, so the vault is checked again before
    // its balance is read.
    accounts.vault.reload()?;

    // Token conservation: the vault lost exactly the refunded amount.
    let expected_vault_balance = vault_balance_before
        .checked_sub(refund_amount)
        .ok_or(FundraiserError::MathOverflow)?;
    require!(
        accounts.vault.amount() == expected_vault_balance,
        FundraiserError::BalanceMismatch
    );

    Ok(())
}
