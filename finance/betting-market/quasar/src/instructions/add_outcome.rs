use quasar_lang::prelude::*;

use crate::errors::BettingError;
use crate::state::{Config, Event, EventStatus, MAX_LABEL_LEN, Outcome};

#[derive(Accounts)]
pub struct AddOutcomeAccountConstraints {
    #[account(mut)]
    pub admin: Signer,

    #[account(seeds(), has_one(admin @ BettingError::Unauthorized))]
    pub config: Pda<Account<Config>>,

    #[account(mut, seeds(event.event_id(), bump = event.bump()))]
    pub event: Pda<Account<Event>>,

    #[account(init(payer = admin), seeds(event, event.outcome_count()))]
    pub outcome: Pda<Account<Outcome>>,

    pub rent: Sysvar<Rent>,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
pub fn handle_add_outcome(accounts: &mut AddOutcomeAccountConstraints, label: &str) -> Result<()> {
    let label_bytes = label.as_bytes();
    require!(
        label_bytes.len() <= MAX_LABEL_LEN,
        BettingError::LabelTooLong
    );
    // Outcomes can only be added to a draft. Once `open_betting` runs, the
    // field of choices is final before the first bet can land.
    require!(
        accounts.event.status() == EventStatus::Draft as u8,
        BettingError::EventNotDraft
    );

    let index = accounts.event.outcome_count();
    let mut label_buffer = [0u8; MAX_LABEL_LEN];
    label_buffer[..label_bytes.len()].copy_from_slice(label_bytes);

    let outcome = Outcome {
        event: *accounts.event.address(),
        index,
        total_amount: 0,
        bet_count: 0,
        bump: accounts.outcome.bump(),
        label_len: label_bytes.len() as u8,
        label: label_buffer,
    };
    accounts.outcome.set_inner(&outcome)?;

    let outcome_count = index.checked_add(1).ok_or(BettingError::MathOverflow)?;
    accounts.event.set_outcome_count(outcome_count)?;
    let open_outcomes = accounts
        .event
        .open_outcomes()
        .checked_add(1)
        .ok_or(BettingError::MathOverflow)?;
    accounts.event.set_open_outcomes(open_outcomes)?;
    Ok(())
}
