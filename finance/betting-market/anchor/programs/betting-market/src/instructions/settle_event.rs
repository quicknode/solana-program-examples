use anchor_lang::prelude::*;

use crate::state::{may_settle, Event};
use anchor_spl::token_interface::{Mint, TokenAccount, TokenInterface};
use anchor_spl::{mint, token};

use crate::{error::BettingError, Config, EventStatus, Outcome};

use super::{transfer_tokens_from_vault, EventSigner};

const BPS_DENOMINATOR: u128 = 10_000;

#[derive(Accounts)]
// The leading underscore is for rustc: `#[derive(Accounts)]` expands
// `_winning_outcome_index` into a path that never reads it, so the plain name warns as
// unused. The `seeds` expression below is the real use.
#[instruction(_winning_outcome_index: u8)]
pub struct SettleEventAccountConstraints {
    #[account(address = config.admin @ BettingError::Unauthorized)]
    pub admin: Signer,

    #[account(seeds = [b"config"],
        bump = config.bump)]
    pub config: BorshAccount<Config>,

    #[account(mint::token_program = token_program, address = config.token_mint)]
    pub token_mint: InterfaceAccount<Mint>,

    #[account(
        mut,
        seeds = [b"event", event.event_id.to_le_bytes()],
        bump = event.bump,
        address = winning_outcome.event,
    )]
    pub event: BorshAccount<Event>,

    #[account(
        seeds = [b"outcome", event.address().as_ref(), &[_winning_outcome_index]],
        bump = winning_outcome.bump,
    )]
    pub winning_outcome: BorshAccount<Outcome>,

    #[account(
        mut,
        associated_token::mint = token_mint,
        associated_token::authority = event,
        associated_token::token_program = token_program,
    )]
    pub vault: InterfaceAccount<TokenAccount>,

    /// CHECK: validated against config.fee_recipient by the `address` constraint.
    #[account(address = config.fee_recipient)]
    pub fee_recipient: UncheckedAccount,

    /// Classic SPL Token SetAuthority can change who controls the ATA
    /// without changing its address. Accept another verified account for
    /// the recipient and stake mint, or omit it when no payment is due.
    #[account(
        mut,
        token::mint = token_mint,
        token::authority = fee_recipient,
        token::token_program = token_program,
    )]
    pub fee_recipient_token_account: Option<InterfaceAccount<TokenAccount>>,

    pub token_program: Interface<TokenInterface>,
}

pub fn handle_settle_event(
    context: &mut Context<SettleEventAccountConstraints>,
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
            .as_mut()
            .ok_or(BettingError::MissingFeeAccount)?;
        // Gather the signing material before the borrow goes away.
        let event_signer = EventSigner::new(&context.accounts.event);
        // `event` signs the transfer below. Release its borrow across the CPI:
        // the runtime rejects a CPI that borrows an account we still hold.
        context.accounts.event.release_borrow()?;

        transfer_tokens_from_vault(
            &mut context.accounts.vault,
            destination,
            fee,
            &context.accounts.token_mint,
            &event_signer,
            &context.accounts.token_program,
        )?;

        // Take the borrow back before writing the settled state through it.
        // Only released on this branch, so only reacquired here.
        context.accounts.event.reacquire_borrow_mut()?;
    }

    let event = &mut context.accounts.event;
    event.status = EventStatus::Settled;
    event.winning_outcome_index = winning_outcome_index;
    event.winning_pool = winning_pool;
    event.distributable_losing_pool = distributable_losing_pool;
    Ok(())
}
