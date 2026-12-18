use quasar_lang::prelude::*;
use quasar_spl::prelude::*;

use crate::errors::BettingError;
use crate::state::{Bet, Event, EventStatus, EventVaultPda};

use super::{event_signer, transfer_checked};

#[derive(Accounts)]
pub struct ClaimWinningsAccountConstraints {
    #[account(mut)]
    pub bettor: Signer,

    pub token_mint: InterfaceAccount<Mint>,

    #[account(mut, seeds(event.event_id(), bump = event.bump()))]
    pub event: Pda<Account<Event>>,

    // Closing the Bet ends the position: the rent goes back to the bettor and a
    // second claim fails because the account no longer exists. The seeds take
    // the outcome the Bet stores and check it against the stored bump, one
    // hash.
    #[account(
        mut,
        close(to = bettor),
        has_one(bettor),
        has_one(event),
        seeds(bet.outcome(), bettor, bump = bet.bump())
    )]
    pub bet: Pda<Account<Bet>>,

    #[account(mut)]
    pub bettor_token_account: InterfaceAccount<TokenAccount>,

    #[account(mut, seeds(event))]
    pub vault: Pda<InterfaceAccount<TokenAccount>, EventVaultPda>,

    pub token_program: Program<Token>,
}

#[inline(always)]
pub fn handle_claim_winnings(accounts: &mut ClaimWinningsAccountConstraints) -> Result<()> {
    require!(
        accounts.event.status() == EventStatus::Settled as u8,
        BettingError::EventNotSettled
    );
    require!(
        accounts.bet.outcome_index() == accounts.event.winning_outcome_index(),
        BettingError::NothingToClaim
    );

    // This Bet account closes when the handler returns, so the event's count
    // of open bets drops by one before any tokens move.
    let open_bets = accounts
        .event
        .open_bets()
        .checked_sub(1)
        .ok_or(BettingError::MathOverflow)?;
    accounts.event.set_open_bets(open_bets)?;

    let stake = accounts.bet.amount();
    let winning_pool = accounts.event.winning_pool();
    let distributable_losing_pool = accounts.event.distributable_losing_pool();

    // Parimutuel split: winners share the losing pool in proportion to their
    // own stake. Multiply in u128 and divide once (floor a single time) so no
    // precision is thrown away.
    let winnings: u64 = (stake as u128)
        .checked_mul(distributable_losing_pool as u128)
        .ok_or(BettingError::MathOverflow)?
        .checked_div(winning_pool as u128)
        .ok_or(BettingError::MathOverflow)?
        .try_into()
        .map_err(|_| BettingError::MathOverflow)?;

    // Winners always get their own stake back on top of their winnings.
    let payout = stake
        .checked_add(winnings)
        .ok_or(BettingError::MathOverflow)?;

    let event_id = accounts.event.event_id();
    let signer = event_signer(&event_id, accounts.event.bump());
    let decimals = accounts.token_mint.decimals();
    transfer_checked(
        &accounts.token_program,
        &mut accounts.vault,
        &accounts.token_mint,
        &mut accounts.bettor_token_account,
        &accounts.event,
        payout,
        decimals,
    )
    .invoke_signed(&signer)
}
