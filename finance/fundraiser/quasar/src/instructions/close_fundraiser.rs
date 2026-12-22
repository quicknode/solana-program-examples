use {
    crate::{
        error::FundraiserError,
        state::{Fundraiser, fundraiser_deadline},
        transfer_checked::transfer_checked,
    },
    quasar_lang::prelude::*,
    quasar_spl::prelude::*,
};

#[derive(Accounts)]
pub struct CloseFundraiserAccountConstraints {
    #[account(mut)]
    pub maker: Signer,

    #[account(
        mut,
        seeds(maker, bump = fundraiser.bump()),
        has_one(maker),
        has_one(vault),
        has_one(mint_to_raise),
        close(to = maker)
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

/// Closes a finished fundraiser and its vault so the maker can raise again.
/// Takes the accounts by value: closing the vault consumes its wrapper.
///
/// The fundraiser PDA is derived from the maker's address alone, so while a
/// fundraiser account exists the maker cannot initialize another one. It
/// closes once no contribution account written for it is still open: after a
/// claim, once `close_contribution` has closed each one; after a failed raise,
/// once the deadline has passed and `refund` has closed each one.
#[inline(always)]
pub fn handle_close_fundraiser(mut accounts: CloseFundraiserAccountConstraints) -> Result<()> {
    if !accounts.fundraiser.claimed() {
        // Closing an unclaimed fundraiser is allowed only after it has ended
        // (now >= start + duration).
        let now = Clock::get()?.unix_timestamp;
        let deadline = fundraiser_deadline(
            accounts.fundraiser.time_started(),
            accounts.fundraiser.duration(),
        )?;
        require!(now >= deadline, FundraiserError::FundraiserNotEnded);

        // A raise that met its target closes after the maker claims it.
        let current_amount = accounts.fundraiser.current_amount();
        require!(
            current_amount < accounts.fundraiser.amount_to_raise(),
            FundraiserError::TargetMet
        );

        // Closing the vault while contributions remain would strand the
        // refunds, so every contributor must have been refunded first.
        require!(current_amount == 0, FundraiserError::RefundsOutstanding);
    }

    // A contribution account left open would be read as a contribution to the
    // next fundraiser at this address.
    require!(
        accounts.fundraiser.open_contributions() == 0,
        FundraiserError::ContributionsOpen
    );

    // The fundraiser PDA signs with the seeds and bump it stores:
    // ["fundraiser", maker, bump].
    let signer = accounts.fundraiser.signer();

    // The claim or the refunds have already paid out every tracked
    // contribution, so anything left in the vault is a direct donation; pay
    // it to the maker rather than burn it with the account.
    let vault_amount = accounts.vault.amount();
    if vault_amount > 0 {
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
        // The transfer was built by hand, so the vault is checked again
        // before its balance is read.
        accounts.vault.reload()?;

        // Token conservation: the vault was fully paid out.
        require!(
            accounts.vault.amount() == 0,
            FundraiserError::BalanceMismatch
        );
    }

    // Close the empty vault, returning its rent to the maker. The
    // `close(to = maker)` constraint then closes the fundraiser account.
    token::close_account(
        &accounts.token_program,
        accounts.vault,
        &mut accounts.maker,
        &accounts.fundraiser,
    )
    .invoke_signed(&signer)
}
