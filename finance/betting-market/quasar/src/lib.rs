#![no_std]

use quasar_lang::{prelude::*, zeropod::ArrayString};

pub mod errors;
pub mod instructions;
pub mod state;

use instructions::{
    AddOutcomeAccountConstraints, CancelEventAccountConstraints, ClaimRefundAccountConstraints,
    ClaimWinningsAccountConstraints, CloseEventAccountConstraints,
    CloseLosingBetAccountConstraints, CloseOutcomeAccountConstraints,
    InitializeConfigAccountConstraints, InitializeEventAccountConstraints,
    OpenBettingAccountConstraints, PlaceBetAccountConstraints, SettleEventAccountConstraints,
};

declare_id!("7LyqAeLR3mK9dfj9LqxWzfKH61VVHzuNpkgW5Y32De74");

/// The `initialize_config` instruction's data.
#[derive(InstructionData)]
pub struct InitializeConfigArgs {
    pub default_fee_bps: u16,
    pub fee_recipient: Address,
}

// Instruction data has one size in Quasar 0.2, and an `ArrayString` takes a
// literal length: 200 and 64 are `MAX_DESCRIPTION_LEN` and `MAX_LABEL_LEN`,
// which `state` holds to those values.

/// The `initialize_event` instruction's data. The description is a `u32`
/// length followed by all 200 bytes of room.
#[derive(InstructionData)]
pub struct InitializeEventArgs {
    pub event_id: u64,
    pub betting_closes_at: i64,
    pub description: ArrayString<200>,
}

/// The `add_outcome` instruction's data. The label is a `u32` length followed
/// by all 64 bytes of room.
#[derive(InstructionData)]
pub struct AddOutcomeArgs {
    pub label: ArrayString<64>,
}

/// The `place_bet` instruction's data.
#[derive(InstructionData)]
pub struct PlaceBetArgs {
    pub amount: u64,
}

/// The `settle_event` instruction's data.
#[derive(InstructionData)]
pub struct SettleEventArgs {
    pub winning_outcome_index: u8,
}

/// Parimutuel betting market. An admin creates events, adds outcomes, opens
/// them to bets, and settles or cancels them; bettors stake a fixed token on an outcome, and winners
/// share the losing pool (net of a program fee) pro-rata to their stake. See
/// README.md for the full walkthrough.
#[program]
mod quasar_betting_market {
    use super::*;

    /// One-time setup: the signer becomes the admin and fixes the stake token
    /// and the default settlement fee (basis points) that each new market
    /// copies at creation.
    #[instruction(0)]
    pub fn initialize_config(
        mut ctx: Ctx<InitializeConfigAccountConstraints, InitializeConfigArgs>,
    ) -> Result<()> {
        let InitializeConfigArgs {
            default_fee_bps,
            fee_recipient,
        } = ctx.data;
        instructions::initialize_config::handle_initialize_config(
            &mut ctx.accounts,
            default_fee_bps,
            fee_recipient,
        )
    }

    /// Admin creates a new market as a draft, fixes when betting closes, and
    /// creates its pool vault.
    #[instruction(1)]
    pub fn initialize_event(
        mut ctx: Ctx<InitializeEventAccountConstraints, InitializeEventArgs>,
    ) -> Result<()> {
        let InitializeEventArgs {
            event_id,
            betting_closes_at,
            description,
        } = ctx.data;
        instructions::initialize_event::handle_initialize_event(
            &mut ctx.accounts,
            event_id,
            betting_closes_at,
            &description,
        )
    }

    /// Admin adds a possible result. Only allowed while the event is a draft.
    #[instruction(2)]
    pub fn add_outcome(mut ctx: Ctx<AddOutcomeAccountConstraints, AddOutcomeArgs>) -> Result<()> {
        let label = ctx.data.label;
        instructions::add_outcome::handle_add_outcome(&mut ctx.accounts, &label)
    }

    /// A bettor stakes tokens on one outcome, before betting closes. The stake
    /// joins the event's pool.
    #[instruction(3)]
    pub fn place_bet(mut ctx: Ctx<PlaceBetAccountConstraints, PlaceBetArgs>) -> Result<()> {
        let amount = ctx.data.amount;
        instructions::place_bet::handle_place_bet(&mut ctx.accounts, amount)
    }

    /// Admin resolves the market once betting has closed: takes the fee from the losing pool and records
    /// the figures winners need to claim their share.
    #[instruction(4)]
    pub fn settle_event(
        mut ctx: Ctx<SettleEventAccountConstraints, SettleEventArgs>,
    ) -> Result<()> {
        let winning_outcome_index = ctx.data.winning_outcome_index;
        instructions::settle_event::handle_settle_event(&mut ctx.accounts, winning_outcome_index)
    }

    /// A winner withdraws their stake plus their pro-rata share of the losing
    /// pool. The Bet account closes.
    #[instruction(5)]
    pub fn claim_winnings(mut ctx: Ctx<ClaimWinningsAccountConstraints>) -> Result<()> {
        instructions::claim_winnings::handle_claim_winnings(&mut ctx.accounts)
    }

    /// A loser closes their worthless bet after settlement, reclaiming the Bet
    /// account's rent.
    #[instruction(6)]
    pub fn close_losing_bet(mut ctx: Ctx<CloseLosingBetAccountConstraints>) -> Result<()> {
        instructions::close_losing_bet::handle_close_losing_bet(&mut ctx.accounts)
    }

    /// Admin voids a draft or unresolved market so bettors can be made whole.
    #[instruction(7)]
    pub fn cancel_event(mut ctx: Ctx<CancelEventAccountConstraints>) -> Result<()> {
        instructions::cancel_event::handle_cancel_event(&mut ctx.accounts)
    }

    /// After a cancellation, a bettor reclaims their exact stake. The Bet
    /// account closes.
    #[instruction(8)]
    pub fn claim_refund(mut ctx: Ctx<ClaimRefundAccountConstraints>) -> Result<()> {
        instructions::claim_refund::handle_claim_refund(&mut ctx.accounts)
    }

    /// Admin finalizes the outcome list and opens the market to bets. Needs at
    /// least two outcomes. Numbered after the existing handlers so their
    /// discriminators stay put.
    #[instruction(9)]
    pub fn open_betting(mut ctx: Ctx<OpenBettingAccountConstraints>) -> Result<()> {
        instructions::open_betting::handle_open_betting(&mut ctx.accounts)
    }

    /// Admin closes one Outcome account of a settled or cancelled event once
    /// every Bet account of the event is closed. The rent returns to the admin.
    #[instruction(10)]
    pub fn close_outcome(mut ctx: Ctx<CloseOutcomeAccountConstraints>) -> Result<()> {
        instructions::close_outcome::handle_close_outcome(&mut ctx.accounts)
    }

    /// Admin closes a settled or cancelled event once its bets and outcomes are
    /// closed: the vault's remaining dust goes to the fee recipient, and the
    /// vault and Event account close, returning their rent to the admin.
    #[instruction(11)]
    pub fn close_event(ctx: Ctx<CloseEventAccountConstraints>) -> Result<()> {
        instructions::close_event::handle_close_event(ctx.accounts)
    }
}
