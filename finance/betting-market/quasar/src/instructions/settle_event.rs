use quasar_lang::prelude::*;
use quasar_spl::prelude::*;

use crate::SettleEventArgs;
use crate::errors::BettingError;
use crate::state::{Config, Event, EventStatus, EventVaultPda, Outcome, may_settle};

use super::{event_signer, transfer_checked};

const BPS_DENOMINATOR: u128 = 10_000;

#[derive(Accounts)]
#[data(SettleEventArgs)]
pub struct SettleEventAccountConstraints {
    #[account(mut)]
    pub admin: Signer,

    #[account(
        seeds(),
        has_one(admin @ BettingError::Unauthorized),
        has_one(token_mint)
    )]
    pub config: Pda<Account<Config>>,

    pub token_mint: InterfaceAccount<Mint>,

    #[account(mut, seeds(event.event_id(), bump = event.bump()))]
    pub event: Pda<Account<Event>>,

    // The seeds tie this account to `winning_outcome_index`, so a mismatched
    // index can't be settled to.
    #[account(
        has_one(event),
        seeds(event, data.winning_outcome_index, bump = winning_outcome.bump())
    )]
    pub winning_outcome: Pda<Account<Outcome>>,

    #[account(mut, seeds(event))]
    pub vault: Pda<InterfaceAccount<TokenAccount>, EventVaultPda>,

    // The fee destination. Must be a token account owned by the config's
    // fee_recipient; the transfer verifies the mint.
    #[account(mut)]
    pub fee_recipient_token_account: InterfaceAccount<TokenAccount>,

    pub token_program: Program<Token>,
}

#[inline(always)]
pub fn handle_settle_event(
    accounts: &mut SettleEventAccountConstraints,
    winning_outcome_index: u8,
) -> Result<()> {
    require!(
        accounts.event.status() == EventStatus::Open as u8,
        BettingError::EventNotOpen
    );
    // Settling before the close time would let the admin end a market early
    // on bettors who were promised the full window.
    let now = Clock::get()?.unix_timestamp;
    require!(
        may_settle(now, accounts.event.betting_closes_at()),
        BettingError::BettingStillOpen
    );
    let winning_pool = accounts.winning_outcome.total_amount();
    require!(winning_pool > 0, BettingError::OutcomeHasNoBets);

    // `owner()` on the wrapper is the program that owns the account (the
    // Token program); dereferencing first reads the token account's owner
    // field.
    require!(
        (*accounts.fee_recipient_token_account).owner() == accounts.config.fee_recipient(),
        BettingError::Unauthorized
    );

    let total_pool = accounts.event.total_pool();
    let losing_pool = total_pool
        .checked_sub(winning_pool)
        .ok_or(BettingError::MathOverflow)?;

    // The fee is only ever charged on the losing side, so a winner can never
    // receive less than they staked. It rounds up, in the program's favor:
    // fee = ceil(losing_pool * fee_bps / 10_000), and the winners share what
    // the fee leaves. fee_bps never exceeds 10_000, so the fee never exceeds
    // the losing pool.
    let fee_bps = accounts.event.fee_bps();
    let fee: u64 = (losing_pool as u128)
        .checked_mul(fee_bps as u128)
        .ok_or(BettingError::MathOverflow)?
        .div_ceil(BPS_DENOMINATOR)
        .try_into()
        .map_err(|_| BettingError::MathOverflow)?;
    let distributable_losing_pool = losing_pool
        .checked_sub(fee)
        .ok_or(BettingError::MathOverflow)?;

    if fee > 0 {
        let event_id = accounts.event.event_id();
        let signer = event_signer(&event_id, accounts.event.bump());
        let decimals = accounts.token_mint.decimals();
        transfer_checked(
            &accounts.token_program,
            &mut accounts.vault,
            &accounts.token_mint,
            &mut accounts.fee_recipient_token_account,
            &accounts.event,
            fee,
            decimals,
        )
        .invoke_signed(&signer)?;
    }

    accounts.event.set_status(EventStatus::Settled as u8)?;
    accounts
        .event
        .set_winning_outcome_index(winning_outcome_index)?;
    accounts.event.set_winning_pool(winning_pool)?;
    accounts
        .event
        .set_distributable_losing_pool(distributable_losing_pool)?;
    Ok(())
}
