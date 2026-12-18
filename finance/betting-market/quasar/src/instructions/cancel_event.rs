use quasar_lang::prelude::*;

use crate::errors::BettingError;
use crate::state::{Config, Event, EventStatus};

// Abandon an event that can't be resolved (e.g. the real-world result is void).
// Bettors then reclaim their exact stakes via `claim_refund`; no fee is taken.
#[derive(Accounts)]
pub struct CancelEventAccountConstraints {
    pub admin: Signer,

    #[account(seeds(), has_one(admin @ BettingError::Unauthorized))]
    pub config: Pda<Account<Config>>,

    #[account(mut, seeds(event.event_id(), bump = event.bump()))]
    pub event: Pda<Account<Event>>,
}

#[inline(always)]
pub fn handle_cancel_event(accounts: &mut CancelEventAccountConstraints) -> Result<()> {
    // A draft or open event can be cancelled; a settled or cancelled one has
    // already taken its exit.
    let status = accounts.event.status();
    require!(
        status == EventStatus::Draft as u8 || status == EventStatus::Open as u8,
        BettingError::EventNotOpen
    );
    accounts.event.set_status(EventStatus::Cancelled as u8)?;
    Ok(())
}
