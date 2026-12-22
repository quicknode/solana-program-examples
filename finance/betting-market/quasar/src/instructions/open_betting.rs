use quasar_lang::prelude::*;

use crate::errors::BettingError;
use crate::state::{Config, Event, EventStatus, betting_is_open};

// Move a draft event to Open. From here the outcome list is final and bettors
// can stake, so the question they bet on is fixed before any money arrives.
#[derive(Accounts)]
pub struct OpenBettingAccountConstraints {
    pub admin: Signer,

    #[account(seeds(), has_one(admin @ BettingError::Unauthorized))]
    pub config: Pda<Account<Config>>,

    #[account(mut, seeds(event.event_id(), bump = event.bump()))]
    pub event: Pda<Account<Event>>,
}

#[inline(always)]
pub fn handle_open_betting(accounts: &mut OpenBettingAccountConstraints) -> Result<()> {
    require!(
        accounts.event.status() == EventStatus::Draft as u8,
        BettingError::EventNotDraft
    );
    // A market with one outcome has no losing side to pay the winners from.
    require!(
        accounts.event.outcome_count() >= 2,
        BettingError::NotEnoughOutcomes
    );
    // Opening after the close time would open a market no one can bet on.
    let now = Clock::get()?.unix_timestamp;
    require!(
        betting_is_open(now, accounts.event.betting_closes_at()),
        BettingError::BettingClosed
    );
    accounts.event.set_status(EventStatus::Open as u8)?;
    Ok(())
}
