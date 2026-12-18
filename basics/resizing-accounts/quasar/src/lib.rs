#![no_std]

use quasar_lang::{prelude::*, zeropod::ArrayString};

pub mod instructions;
pub use instructions::{InitializeAccountConstraints, UpdateAccountConstraints};
pub mod state;
pub use state::*;

declare_id!("Fod47xKXjdHVQDzkFPBvfdWLm8gEAV4iMSXkfUzCHiSD");

/// The new message: a `u32` length followed by 800 bytes of room.
///
/// Instruction data has one size in Quasar 0.2, so every instruction sends
/// all of the room, however short the message. A 1024-byte room, the
/// account's capacity, would make `initialize` about 1,330 bytes as a
/// transaction, past the 1,232-byte limit. With 800 bytes, `initialize` (two
/// signatures) fits with space left for compute-budget instructions. The
/// capacity is a literal because the IDL build reads it from the source.
#[derive(InstructionData)]
pub struct MessageArgs {
    pub message: ArrayString<800>,
}

#[program]
mod quasar_realloc {
    use super::*;

    /// Create a message account with an initial message.
    #[instruction(0)]
    pub fn initialize(mut ctx: Ctx<InitializeAccountConstraints, MessageArgs>) -> Result<()> {
        let message = ctx.data.message;
        instructions::handle_initialize(&mut ctx.accounts, &message)
    }

    /// Update the message, resizing the account to fit it.
    #[instruction(1)]
    pub fn update(mut ctx: Ctx<UpdateAccountConstraints, MessageArgs>) -> Result<()> {
        let message = ctx.data.message;
        instructions::handle_update(&mut ctx.accounts, &message)
    }
}
