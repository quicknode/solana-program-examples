use quasar_lang::prelude::*;
use quasar_spl::prelude::*;

use crate::errors::BettingError;
use crate::state::{Config, Event, EventStatus, EventVaultPda};

use super::{event_signer, transfer_checked};

// Close a finished event: pay whatever the vault still holds to the fee
// recipient, close the vault, and close the Event account, returning both
// rents to the admin, who paid them. After settlement the vault holds only
// the dust that flooring each winner's share left behind; after a
// cancellation and its refunds it holds nothing.
#[derive(Accounts)]
pub struct CloseEventAccountConstraints {
    #[account(mut)]
    pub admin: Signer,

    #[account(
        seeds(),
        has_one(admin @ BettingError::Unauthorized),
        has_one(token_mint)
    )]
    pub config: Pda<Account<Config>>,

    pub token_mint: InterfaceAccount<Mint>,

    // The `close(to = admin)` constraint closes the Event account once the
    // handler has closed the vault it signs for.
    #[account(
        mut,
        close(to = admin),
        seeds(event.event_id(), bump = event.bump())
    )]
    pub event: Pda<Account<Event>>,

    #[account(mut, seeds(event))]
    pub vault: Pda<InterfaceAccount<TokenAccount>, EventVaultPda>,

    // Where the vault's remainder goes. Must be a token account owned by the
    // config's fee_recipient, as in `settle_event`; the transfer verifies the
    // mint.
    #[account(mut)]
    pub fee_recipient_token_account: InterfaceAccount<TokenAccount>,

    pub token_program: Program<Token>,
}

/// Takes the accounts by value: closing the vault consumes its wrapper.
#[inline(always)]
pub fn handle_close_event(mut accounts: CloseEventAccountConstraints) -> Result<()> {
    let status = accounts.event.status();
    require!(
        status == EventStatus::Settled as u8 || status == EventStatus::Cancelled as u8,
        BettingError::EventNotFinished
    );
    // Every claim and refund reads the event, so the event outlives every
    // Bet account of it.
    require!(accounts.event.open_bets() == 0, BettingError::BetsStillOpen);
    // Every Outcome account of the event must already be closed. Outcome
    // addresses derive from the event's, and the event's from the
    // admin-supplied `event_id`, so a later event created with the same
    // `event_id` reuses this event's address and its outcome addresses. An
    // Outcome left behind would make that event's first `add_outcome` fail,
    // because `init` refuses an account that already exists.
    require!(
        accounts.event.open_outcomes() == 0,
        BettingError::OutcomesStillOpen
    );

    // `owner()` on the wrapper is the program that owns the account (the
    // Token program); dereferencing first reads the token account's owner
    // field.
    require!(
        (*accounts.fee_recipient_token_account).owner() == accounts.config.fee_recipient(),
        BettingError::Unauthorized
    );

    let event_id = accounts.event.event_id();
    let signer = event_signer(&event_id, accounts.event.bump());

    // Winners' shares are floored, so a settled vault can hold a few minor
    // units nobody has a claim on; they go to the fee recipient with the fee.
    let remainder = accounts.vault.amount();
    if remainder > 0 {
        let decimals = accounts.token_mint.decimals();
        transfer_checked(
            &accounts.token_program,
            &mut accounts.vault,
            &accounts.token_mint,
            &mut accounts.fee_recipient_token_account,
            &accounts.event,
            remainder,
            decimals,
        )
        .invoke_signed(&signer)?;
        // The transfer was built by hand, so the vault is checked again
        // before it is passed to the next call.
        accounts.vault.reload()?;
    }

    // The Event account itself is closed by its `close(to = admin)`
    // constraint.
    token::close_account(
        &accounts.token_program,
        accounts.vault,
        &mut accounts.admin,
        &accounts.event,
    )
    .invoke_signed(&signer)
}
