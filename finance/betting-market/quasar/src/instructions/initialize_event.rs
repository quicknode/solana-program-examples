use quasar_lang::{prelude::*, system, sysvar::RentSource, wrapper::ProgramId};
use quasar_spl::prelude::*;

use crate::InitializeEventArgs;
use crate::errors::BettingError;
use crate::state::{Config, Event, EventStatus, EventVaultPda, MAX_DESCRIPTION_LEN};

use super::initialize_account3;

/// The length of a classic SPL Token account.
const TOKEN_ACCOUNT_LEN: usize = 165;

#[derive(Accounts)]
#[data(InitializeEventArgs)]
pub struct InitializeEventAccountConstraints {
    #[account(mut)]
    pub admin: Signer,

    #[account(
        mut,
        seeds(),
        has_one(admin @ BettingError::Unauthorized),
        has_one(token_mint)
    )]
    pub config: Pda<Account<Config>>,

    pub token_mint: InterfaceAccount<Mint>,

    #[account(init(payer = admin), seeds(data.event_id))]
    pub event: Pda<Account<Event>>,

    // The single pool for the whole market: a program-derived token account
    // whose authority is the Event PDA. Quasar 0.2.0's `init(..), token(..)`
    // takes no `seeds`, so the handler creates it at its PDA and initializes
    // it with hand-built calls.
    #[account(mut, seeds(event))]
    pub vault: Pda<UncheckedAccount, EventVaultPda>,

    pub rent: Sysvar<Rent>,
    pub token_program: Program<Token>,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
pub fn handle_initialize_event(
    accounts: &mut InitializeEventAccountConstraints,
    event_id: u64,
    betting_closes_at: i64,
    description: &str,
) -> Result<()> {
    let description_bytes = description.as_bytes();
    require!(
        description_bytes.len() <= MAX_DESCRIPTION_LEN,
        BettingError::DescriptionTooLong
    );
    // A close time already passed would make a market no one can bet on.
    let now = Clock::get()?.unix_timestamp;
    require!(betting_closes_at > now, BettingError::CloseTimeInPast);

    let mut description_buffer = [0u8; MAX_DESCRIPTION_LEN];
    description_buffer[..description_bytes.len()].copy_from_slice(description_bytes);

    let event = Event {
        event_id,
        outcome_count: 0,
        open_outcomes: 0,
        open_bets: 0,
        total_pool: 0,
        // Starts as a draft: outcomes are added before anyone can bet.
        status: EventStatus::Draft as u8,
        betting_closes_at,
        fee_bps: accounts.config.default_fee_bps(),
        winning_outcome_index: 0,
        winning_pool: 0,
        distributable_losing_pool: 0,
        bump: accounts.event.bump(),
        description_len: description_bytes.len() as u8,
        description: description_buffer,
    };
    accounts.event.set_inner(&event)?;

    // Create the vault at its PDA, owned by the Token program, then make it a
    // token account of the stake mint with the event as its authority.
    let event_key = *accounts.event.address();
    let vault_signer = EventVaultPda::seeds(&event_key).with_bump(accounts.vault.bump());
    system::create(
        &accounts.system_program,
        &accounts.admin,
        &mut accounts.vault,
        TOKEN_ACCOUNT_LEN,
        &Token::ID,
        Some(&vault_signer),
        &RentSource::new(Some(accounts.rent.entry())),
    )?;
    initialize_account3(
        &accounts.token_program,
        &mut accounts.vault,
        &accounts.token_mint,
        &event_key,
    )
    .invoke()?;

    let event_count = accounts
        .config
        .event_count()
        .checked_add(1)
        .ok_or(BettingError::MathOverflow)?;
    accounts.config.set_event_count(event_count)?;
    Ok(())
}
