#![no_std]

use quasar_lang::prelude::*;

mod error;
pub use error::EscrowError;
pub mod instructions;
use instructions::{
    CancelOfferAccountConstraints, MakeOfferAccountConstraints, TakeOfferAccountConstraints,
};
pub mod state;
pub use state::Offer;
mod transfer_checked;

declare_id!("qbuMdeYxYJXBjU6C6qFKjZKjXmrU83eDQomHdrch826");

/// The `make_offer` instruction's data: the offer's id (its address seed),
/// the token A amount the maker deposits, and the token B amount they want.
#[derive(InstructionData)]
pub struct MakeOfferArgs {
    pub id: u64,
    pub deposit: u64,
    pub receive: u64,
}

/// The `take_offer` instruction's data: the terms the taker signs for.
#[derive(InstructionData)]
pub struct TakeOfferArgs {
    pub minimum_token_a_out: u64,
    pub maximum_token_b_in: u64,
}

/// Token escrow program: a maker deposits token A into a vault and specifies
/// how much of token B they want in return. A taker fulfils the offer by
/// sending the requested token B and receiving the deposited token A.
#[program]
mod quasar_escrow {
    use super::*;

    #[instruction(0)]
    pub fn make_offer(mut ctx: Ctx<MakeOfferAccountConstraints, MakeOfferArgs>) -> Result<()> {
        let MakeOfferArgs {
            id,
            deposit,
            receive,
        } = ctx.data;
        instructions::make_offer::handle_validate_offer(deposit, receive)?;
        instructions::make_offer::handle_make_offer(&mut ctx.accounts, id, receive)?;
        instructions::make_offer::handle_deposit_tokens(&mut ctx.accounts, deposit)
    }

    /// The taker signs the terms they agreed to. An offer's address is its
    /// maker and id, so a maker can cancel and re-make the same id at worse
    /// terms while the taker's transaction is in flight; these bounds make
    /// that transaction fail instead of trading at the new terms.
    #[instruction(1)]
    pub fn take_offer(mut ctx: Ctx<TakeOfferAccountConstraints, TakeOfferArgs>) -> Result<()> {
        instructions::take_offer::handle_check_offer_terms(
            &ctx.accounts,
            ctx.data.minimum_token_a_out,
            ctx.data.maximum_token_b_in,
        )?;
        instructions::take_offer::handle_transfer_tokens(&mut ctx.accounts)?;
        instructions::take_offer::handle_withdraw_tokens_and_close_take(ctx.accounts)
    }

    #[instruction(2)]
    pub fn cancel_offer(ctx: Ctx<CancelOfferAccountConstraints>) -> Result<()> {
        instructions::cancel_offer::handle_withdraw_tokens_and_close_cancel_offer(ctx.accounts)
    }
}
