use quasar_lang::prelude::*;

use crate::errors::BettingError;
use crate::state::{Bet, Event, EventStatus};

// A losing bet pays nothing, but its account still holds rent. Closing it
// returns the rent to the bettor. Winning bets must go through claim_winnings
// instead, which also pays out the stake and winnings.
#[derive(Accounts)]
pub struct CloseLosingBetAccountConstraints {
    #[account(mut)]
    pub bettor: Signer,

    #[account(mut, seeds(event.event_id(), bump = event.bump()))]
    pub event: Pda<Account<Event>>,

    // The seeds take the outcome the Bet stores and check it against the
    // stored bump, one hash.
    #[account(
        mut,
        close(to = bettor),
        has_one(bettor),
        has_one(event),
        seeds(bet.outcome(), bettor, bump = bet.bump())
    )]
    pub bet: Pda<Account<Bet>>,
}

#[inline(always)]
pub fn handle_close_losing_bet(accounts: &mut CloseLosingBetAccountConstraints) -> Result<()> {
    require!(
        accounts.event.status() == EventStatus::Settled as u8,
        BettingError::EventNotSettled
    );
    require!(
        accounts.bet.outcome_index() != accounts.event.winning_outcome_index(),
        BettingError::BetWon
    );

    // This Bet account closes when the handler returns, so the event's count
    // of open bets drops by one.
    let open_bets = accounts
        .event
        .open_bets()
        .checked_sub(1)
        .ok_or(BettingError::MathOverflow)?;
    accounts.event.set_open_bets(open_bets)?;

    Ok(())
}
