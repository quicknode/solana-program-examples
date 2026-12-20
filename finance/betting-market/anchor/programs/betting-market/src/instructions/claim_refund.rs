use anchor_lang::prelude::*;

use crate::state::Event;
use anchor_spl::mint;
use anchor_spl::token_interface::{Mint, TokenAccount, TokenInterface};

use crate::{error::BettingError, Bet, Config, EventStatus};

use super::{transfer_tokens_from_vault, EventSigner};

#[derive(Accounts)]
pub struct ClaimRefundAccountConstraints {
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
    // a second refund fails because the account no longer exists.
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

pub fn handle_claim_refund(context: &mut Context<ClaimRefundAccountConstraints>) -> Result<()> {
    require!(
        context.accounts.event.status == EventStatus::Cancelled,
        BettingError::EventNotCancelled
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

    // Gather the signing material before the borrow goes away.
    let event_signer = EventSigner::new(&context.accounts.event);
    // `event` signs the transfer below. Release its borrow across
    // the CPI: the runtime rejects a CPI that borrows an account we hold.
    context.accounts.event.release_borrow()?;

    transfer_tokens_from_vault(
        &mut context.accounts.vault,
        &mut context.accounts.bettor_token_account,
        stake,
        &context.accounts.token_mint,
        &event_signer,
        &context.accounts.token_program,
    )?;

    // Take the borrow back before the derive's exit path touches `event` again.
    context.accounts.event.reacquire_borrow_mut()?;

    Ok(())
}
