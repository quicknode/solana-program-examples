use anchor_lang::prelude::*;

use crate::state::Event;
use anchor_spl::mint;
use anchor_spl::token_interface::{Mint, TokenAccount, TokenInterface};

use crate::{error::BettingError, Bet, Config, EventStatus};

use super::{transfer_tokens_from_vault, EventSigner};

#[derive(Accounts)]
pub struct ClaimWinningsAccountConstraints {
    #[account(mut, address = bet.bettor)]
    pub bettor: Signer,

    #[account(seeds = [b"config"], bump = config.bump)]
    pub config: BorshAccount<Config>,

    // The token every event stakes in. Without the tie to `config`, the
    // vault below could be the event's token account for any token.
    #[account(mint::token_program = token_program, address = config.token_mint)]
    pub token_mint: InterfaceAccount<Mint>,

    // `mut` because the handler lowers `open_bets`, and because the borrow
    // released for the vault CPI below has to be reacquired: v2 has no
    // read-only reacquire, and the derive dereferences `event` again when it
    // checks the constraints that name it.
    #[account(
        mut,
        seeds = [b"event", event.event_id.to_le_bytes()],
        bump = event.bump,
        address = bet.event,
    )]
    pub event: BorshAccount<Event>,

    // Closing the Bet ends the position: the rent goes back to the bettor and
    // a second claim fails because the account no longer exists.
    #[account(
        mut,
        close = bettor,
        seeds = [b"bet", bet.outcome.as_ref(), bettor.address().as_ref()],
        bump = bet.bump,
    )]
    pub bet: BorshAccount<Bet>,

    #[account(
        mut,
        associated_token::mint = token_mint,
        associated_token::authority = bettor,
        associated_token::token_program = token_program,
    )]
    pub bettor_token_account: InterfaceAccount<TokenAccount>,

    #[account(
        mut,
        associated_token::mint = token_mint,
        associated_token::authority = event,
        associated_token::token_program = token_program,
    )]
    pub vault: InterfaceAccount<TokenAccount>,

    pub token_program: Interface<TokenInterface>,
}

pub fn handle_claim_winnings(context: &mut Context<ClaimWinningsAccountConstraints>) -> Result<()> {
    require!(
        context.accounts.event.status == EventStatus::Settled,
        BettingError::EventNotSettled
    );
    require!(
        context.accounts.bet.outcome_index == context.accounts.event.winning_outcome_index,
        BettingError::NothingToClaim
    );

    // This Bet account closes when the handler returns, so the event's count
    // of open bets drops by one before any tokens move.
    context.accounts.event.open_bets = context
        .accounts
        .event
        .open_bets
        .checked_sub(1)
        .ok_or(BettingError::MathOverflow)?;

    let stake = context.accounts.bet.amount;
    // Total staked on the winning outcome, and the losers' stakes after the fee.
    let winning_pool = context.accounts.event.winning_pool;
    let distributable_losing_pool = context.accounts.event.distributable_losing_pool;

    // Parimutuel split: winners share the losing pool in proportion to their
    // own stake. Work in u128 and divide once, after the multiply, so the
    // result is floored a single time - dividing first would throw away
    // precision. The floor leaves at most a few minor units of dust in the vault.
    let losing_pool_share_numerator = (stake as u128)
        .checked_mul(distributable_losing_pool as u128)
        .ok_or(BettingError::MathOverflow)?;
    let winnings: u64 = losing_pool_share_numerator
        .checked_div(winning_pool as u128)
        .ok_or(BettingError::MathOverflow)?
        .try_into()
        .map_err(|_| BettingError::MathOverflow)?;

    // Winners always get their own stake back on top of their winnings.
    let payout = stake
        .checked_add(winnings)
        .ok_or(BettingError::MathOverflow)?;

    // Gather the signing material before the borrow goes away.
    let event_signer = EventSigner::new(&context.accounts.event);
    // `event` signs the transfer below. Release its borrow across
    // the CPI: the runtime rejects a CPI that borrows an account we hold.
    context.accounts.event.release_borrow()?;

    transfer_tokens_from_vault(
        &mut context.accounts.vault,
        &mut context.accounts.bettor_token_account,
        payout,
        &context.accounts.token_mint,
        &event_signer,
        &context.accounts.token_program,
    )?;

    // Take the borrow back before the derive's exit path touches `event` again.
    context.accounts.event.reacquire_borrow_mut()?;

    Ok(())
}
