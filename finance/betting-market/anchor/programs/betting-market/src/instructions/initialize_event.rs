use anchor_lang::prelude::*;

use crate::state::Event;
use anchor_spl::mint;
use anchor_spl::{
    associated_token::AssociatedToken,
    token_interface::{Mint, TokenAccount, TokenInterface},
};

use crate::{error::BettingError, Config, EventStatus};

pub const MAX_DESCRIPTION_LEN: usize = 200;

#[derive(Accounts)]
// The leading underscore is for rustc: `#[derive(Accounts)]` expands
// `_event_id` into a path that never reads it, so the plain name warns as
// unused. The `seeds` expression below is the real use.
#[instruction(_event_id: u64)]
pub struct InitializeEventAccountConstraints {
    #[account(mut, address = config.admin @ BettingError::Unauthorized)]
    pub admin: Signer,

    #[account(mut,
        seeds = [b"config"],
        bump = config.bump)]
    pub config: BorshAccount<Config>,

    #[account(mint::token_program = token_program, address = config.token_mint)]
    pub token_mint: InterfaceAccount<Mint>,

    #[account(
        init,
        payer = admin,
        space = Event::DISCRIMINATOR.len() + Event::INIT_SPACE,
        seeds = [b"event", _event_id.to_le_bytes()],
        bump
    )]
    pub event: BorshAccount<Event>,

    // The single pool for the whole market: an ATA owned by the Event PDA.
    // `init_if_needed`, not `init`: the vault's address is the event PDA's
    // associated token account, and the event PDA comes only from the event
    // id, so anyone can create the vault for any id before the admin uses it.
    // With `init`, that would stop the admin from ever opening an event with
    // that id: only this program can close the vault, and only in
    // `close_event`, which needs the event to exist.
    #[account(
        init_if_needed,
        payer = admin,
        associated_token::mint = token_mint,
        associated_token::authority = event,
        associated_token::token_program = token_program
    )]
    pub vault: InterfaceAccount<TokenAccount>,

    pub associated_token_program: Program<AssociatedToken>,
    pub token_program: Interface<TokenInterface>,
    pub system_program: Program<System>,
}

pub fn handle_initialize_event(
    context: &mut Context<InitializeEventAccountConstraints>,
    event_id: u64,
    betting_closes_at: i64,
    description: String,
) -> Result<()> {
    require!(
        description.len() <= MAX_DESCRIPTION_LEN,
        BettingError::DescriptionTooLong
    );
    // A close time already passed would make a market no one can bet on.
    let now = Clock::get()?.unix_timestamp;
    require!(betting_closes_at > now, BettingError::CloseTimeInPast);

    *context.accounts.event = Event {
        event_id,
        description,
        outcome_count: 0,
        open_outcomes: 0,
        open_bets: 0,
        total_pool: 0,
        // Starts as a draft: outcomes are added before anyone can bet.
        status: EventStatus::Draft,
        betting_closes_at,
        fee_bps: context.accounts.config.default_fee_bps,
        winning_outcome_index: 0,
        winning_pool: 0,
        distributable_losing_pool: 0,
        bump: context.bumps.event,
    };

    context.accounts.config.event_count += 1;
    Ok(())
}
