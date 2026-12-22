use anchor_lang::prelude::*;
use anchor_spl::token_interface::{Mint, TokenAccount, TokenInterface};

use crate::{error::BettingError, Bet, Config, Event, EventStatus};

use super::transfer_tokens_from_vault;

#[derive(Accounts)]
pub struct ClaimRefundAccountConstraints<'info> {
    #[account(mut)]
    pub bettor: Signer<'info>,

    // The token every event stakes in. Without the tie to `token_mint`,
    // the vault below could be the event's token account for any token.
    #[account(
        seeds = [b"config"],
        bump = config.bump,
        has_one = token_mint,
    )]
    pub config: Account<'info, Config>,

    #[account(mint::token_program = token_program)]
    pub token_mint: InterfaceAccount<'info, Mint>,

    #[account(
        mut,
        seeds = [b"event", event.event_id.to_le_bytes().as_ref()],
        bump = event.bump,
    )]
    pub event: Account<'info, Event>,

    // Closing the Bet ends the position: the rent goes back to the bettor and
    // a second refund fails because the account no longer exists.
    #[account(
        mut,
        close = bettor,
        has_one = bettor,
        has_one = event,
        seeds = [b"bet", bet.outcome.as_ref(), bettor.key().as_ref()],
        bump = bet.bump,
    )]
    pub bet: Account<'info, Bet>,

    #[account(
        mut,
        associated_token::mint = token_mint,
        associated_token::authority = bettor,
        associated_token::token_program = token_program,
    )]
    pub bettor_token_account: InterfaceAccount<'info, TokenAccount>,

    #[account(
        mut,
        associated_token::mint = token_mint,
        associated_token::authority = event,
        associated_token::token_program = token_program,
    )]
    pub vault: InterfaceAccount<'info, TokenAccount>,

    pub token_program: Interface<'info, TokenInterface>,
}

pub fn handle_claim_refund(context: Context<ClaimRefundAccountConstraints>) -> Result<()> {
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

    let event_id = context.accounts.event.event_id;
    let event_bump = context.accounts.event.bump;
    transfer_tokens_from_vault(
        &context.accounts.vault,
        &context.accounts.bettor_token_account,
        stake,
        &context.accounts.token_mint,
        &context.accounts.event.to_account_info(),
        &context.accounts.token_program,
        event_id,
        event_bump,
    )?;

    Ok(())
}
