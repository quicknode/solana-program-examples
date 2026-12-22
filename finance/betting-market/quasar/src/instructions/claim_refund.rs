use quasar_lang::prelude::*;
use quasar_spl::prelude::*;

use crate::errors::BettingError;
use crate::state::{Bet, Event, EventStatus, EventVaultPda};

use super::{event_signer, transfer_checked};

#[derive(Accounts)]
pub struct ClaimRefundAccountConstraints {
    #[account(mut)]
    pub bettor: Signer,

    pub token_mint: InterfaceAccount<Mint>,

    #[account(mut, seeds(event.event_id(), bump = event.bump()))]
    pub event: Pda<Account<Event>>,

    // Closing the Bet ends the position: the rent goes back to the bettor and a
    // second refund fails because the account no longer exists. The seeds take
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
pub fn handle_claim_refund(accounts: &mut ClaimRefundAccountConstraints) -> Result<()> {
    require!(
        accounts.event.status() == EventStatus::Cancelled as u8,
        BettingError::EventNotCancelled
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

    let event_id = accounts.event.event_id();
    let signer = event_signer(&event_id, accounts.event.bump());
    let decimals = accounts.token_mint.decimals();
    transfer_checked(
        &accounts.token_program,
        &mut accounts.vault,
        &accounts.token_mint,
        &mut accounts.bettor_token_account,
        &accounts.event,
        stake,
        decimals,
    )
    .invoke_signed(&signer)
}
