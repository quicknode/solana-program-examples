use anchor_lang::prelude::*;
use anchor_spl::token_interface::{Mint, TokenAccount, TokenInterface};

use crate::{error::BettingError, may_settle, Config, Event, EventStatus, Outcome};

use super::transfer_tokens_from_vault;

const BPS_DENOMINATOR: u128 = 10_000;

#[derive(Accounts)]
#[instruction(winning_outcome_index: u8)]
pub struct SettleEventAccountConstraints<'info> {
    pub admin: Signer<'info>,

    #[account(
        seeds = [b"config"],
        bump = config.bump,
        has_one = admin @ BettingError::Unauthorized,
        has_one = token_mint,
        has_one = fee_recipient,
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

    #[account(
        has_one = event,
        seeds = [b"outcome", event.key().as_ref(), &[winning_outcome_index]],
        bump = winning_outcome.bump,
    )]
    pub winning_outcome: Account<'info, Outcome>,

    #[account(
        mut,
        associated_token::mint = token_mint,
        associated_token::authority = event,
        associated_token::token_program = token_program,
    )]
    pub vault: InterfaceAccount<'info, TokenAccount>,

    /// CHECK: validated against config.fee_recipient by the `has_one` above.
    pub fee_recipient: UncheckedAccount<'info>,

    /// Classic SPL Token SetAuthority can change who controls the ATA
    /// without changing its address. Accept another verified account for
    /// the recipient and stake mint, or omit it when no payment is due.
    #[account(
        mut,
        token::mint = token_mint,
        token::authority = fee_recipient,
        token::token_program = token_program,
    )]
    pub fee_recipient_token_account: Option<InterfaceAccount<'info, TokenAccount>>,

    pub token_program: Interface<'info, TokenInterface>,
}

pub fn handle_settle_event(
    context: Context<SettleEventAccountConstraints>,
    winning_outcome_index: u8,
) -> Result<()> {
    require!(
        context.accounts.event.status == EventStatus::Open,
        BettingError::EventNotOpen
    );
    // Settling before the close time would let the admin end a market early
    // on bettors who were promised the full window.
    let now = Clock::get()?.unix_timestamp;
    require!(
        may_settle(now, context.accounts.event.betting_closes_at),
        BettingError::BettingStillOpen
    );
    require!(
        context.accounts.winning_outcome.total_amount > 0,
        BettingError::OutcomeHasNoBets
    );

    let winning_pool = context.accounts.winning_outcome.total_amount;
    let total_pool = context.accounts.event.total_pool;
    let losing_pool = total_pool - winning_pool;

    // Winners always get their own stake back; the fee is only ever charged on
    // the losing side, so a winner can never receive less than they staked.
    // The fee rounds up, in the program's favor: fee = ceil(losing_pool *
    // fee_bps / 10_000), and the winners share what the fee leaves. fee_bps
    // never exceeds 10_000, so the fee never exceeds the losing pool.
    let fee = (losing_pool as u128 * context.accounts.event.fee_bps as u128)
        .div_ceil(BPS_DENOMINATOR) as u64;
    let distributable_losing_pool = losing_pool - fee;

    if fee > 0 {
        let destination = context
            .accounts
            .fee_recipient_token_account
            .as_ref()
            .ok_or(BettingError::MissingFeeAccount)?;
        let event_id = context.accounts.event.event_id;
        let event_bump = context.accounts.event.bump;
        transfer_tokens_from_vault(
            &context.accounts.vault,
            destination,
            fee,
            &context.accounts.token_mint,
            &context.accounts.event.to_account_info(),
            &context.accounts.token_program,
            event_id,
            event_bump,
        )?;
    }

    let event = &mut context.accounts.event;
    event.status = EventStatus::Settled;
    event.winning_outcome_index = winning_outcome_index;
    event.winning_pool = winning_pool;
    event.distributable_losing_pool = distributable_losing_pool;
    Ok(())
}
