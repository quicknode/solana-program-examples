use quasar_lang::prelude::*;

use crate::errors::BettingError;
use crate::state::{Config, Event, EventStatus, Outcome};

// Close one Outcome account of a finished event and return its rent to the
// admin, who paid it. The event's accounts close in the reverse of the order
// they were created: every Bet of the event before any Outcome, and every
// Outcome before `close_event` can close the event.
#[derive(Accounts)]
pub struct CloseOutcomeAccountConstraints {
    #[account(mut)]
    pub admin: Signer,

    #[account(seeds(), has_one(admin @ BettingError::Unauthorized))]
    pub config: Pda<Account<Config>>,

    #[account(mut, seeds(event.event_id(), bump = event.bump()))]
    pub event: Pda<Account<Event>>,

    #[account(
        mut,
        close(to = admin),
        has_one(event),
        seeds(event, outcome.index(), bump = outcome.bump())
    )]
    pub outcome: Pda<Account<Outcome>>,
}

#[inline(always)]
pub fn handle_close_outcome(accounts: &mut CloseOutcomeAccountConstraints) -> Result<()> {
    let status = accounts.event.status();
    require!(
        status == EventStatus::Settled as u8 || status == EventStatus::Cancelled as u8,
        BettingError::EventNotFinished
    );
    // No claim, refund or losing-bet close reads the Outcome: each re-derives
    // the Bet address from the outcome pubkey the Bet stores, which stays
    // valid as bytes after the Outcome closes. This check is an ordering
    // rule, not something those handlers need: an Outcome stays open for as
    // long as any Bet of the event names it by address, so no live position
    // ever points at an address the program has emptied, and the event's
    // `open_bets` counter is the gate.
    require!(accounts.event.open_bets() == 0, BettingError::BetsStillOpen);

    let open_outcomes = accounts
        .event
        .open_outcomes()
        .checked_sub(1)
        .ok_or(BettingError::MathOverflow)?;
    accounts.event.set_open_outcomes(open_outcomes)?;
    Ok(())
}
