use quasar_lang::prelude::*;
use quasar_spl::prelude::*;

use crate::errors::BettingError;
use crate::state::{Bet, Config, Event, EventStatus, EventVaultPda, Outcome, betting_is_open};

use super::transfer_checked;

#[derive(Accounts)]
pub struct PlaceBetAccountConstraints {
    #[account(mut)]
    pub bettor: Signer,

    #[account(seeds(), has_one(token_mint))]
    pub config: Pda<Account<Config>>,

    pub token_mint: InterfaceAccount<Mint>,

    #[account(mut, seeds(event.event_id(), bump = event.bump()))]
    pub event: Pda<Account<Event>>,

    #[account(
        mut,
        has_one(event),
        seeds(event, outcome.index(), bump = outcome.bump())
    )]
    pub outcome: Pda<Account<Outcome>>,

    #[account(mut)]
    pub bettor_token_account: InterfaceAccount<TokenAccount>,

    #[account(mut, seeds(event))]
    pub vault: Pda<InterfaceAccount<TokenAccount>, EventVaultPda>,

    // init(idempotent): the first bet on this outcome creates the Bet; a
    // re-bet reuses it and tops up `amount`.
    #[account(init(payer = bettor, idempotent), seeds(outcome, bettor))]
    pub bet: Pda<Account<Bet>>,

    pub rent: Sysvar<Rent>,
    pub token_program: Program<Token>,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
pub fn handle_place_bet(accounts: &mut PlaceBetAccountConstraints, amount: u64) -> Result<()> {
    require!(amount > 0, BettingError::ZeroAmount);
    require!(
        accounts.event.status() == EventStatus::Open as u8,
        BettingError::EventNotOpen
    );
    let now = Clock::get()?.unix_timestamp;
    require!(
        betting_is_open(now, accounts.event.betting_closes_at()),
        BettingError::BettingClosed
    );

    let decimals = accounts.token_mint.decimals();
    transfer_checked(
        &accounts.token_program,
        &mut accounts.bettor_token_account,
        &accounts.token_mint,
        &mut accounts.vault,
        &accounts.bettor,
        amount,
        decimals,
    )
    .invoke()?;

    let bettor_key = *accounts.bettor.address();
    let event_key = *accounts.event.address();
    let outcome_key = *accounts.outcome.address();
    let outcome_index = accounts.outcome.index();

    // A fresh init(idempotent) Bet has amount 0; that is how we tell a first
    // bet on this outcome from a top-up, and it gates the per-outcome
    // bookkeeping.
    let current_amount = accounts.bet.amount();
    let is_new_bet = current_amount == 0;
    let new_amount = current_amount
        .checked_add(amount)
        .ok_or(BettingError::MathOverflow)?;

    let bet = Bet {
        bettor: bettor_key,
        event: event_key,
        outcome: outcome_key,
        outcome_index,
        amount: new_amount,
        bump: accounts.bet.bump(),
    };
    accounts.bet.set_inner(&bet)?;

    let total_amount = accounts
        .outcome
        .total_amount()
        .checked_add(amount)
        .ok_or(BettingError::MathOverflow)?;
    accounts.outcome.set_total_amount(total_amount)?;
    if is_new_bet {
        let bet_count = accounts
            .outcome
            .bet_count()
            .checked_add(1)
            .ok_or(BettingError::MathOverflow)?;
        accounts.outcome.set_bet_count(bet_count)?;
    }

    let total_pool = accounts
        .event
        .total_pool()
        .checked_add(amount)
        .ok_or(BettingError::MathOverflow)?;
    accounts.event.set_total_pool(total_pool)?;
    if is_new_bet {
        let open_bets = accounts
            .event
            .open_bets()
            .checked_add(1)
            .ok_or(BettingError::MathOverflow)?;
        accounts.event.set_open_bets(open_bets)?;
    }

    Ok(())
}
