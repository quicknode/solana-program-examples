#![no_std]

use quasar_lang::{prelude::*, zeropod::ArrayString};

pub mod instructions;
pub use instructions::ParkAccountConstraints;

declare_id!("DgoL5J44aspizyUs9fcnpGEUJjWTLJRCfx8eYtUMYczf");

/// The `go_to_park` instruction's data: the visitor's height, then a name of
/// at most 50 bytes. Instruction data has one size in Quasar 0.2, so the name
/// is a `u32` length followed by all 50 bytes of room.
#[derive(InstructionData)]
pub struct GoToParkArgs {
    pub height: u32,
    pub name: ArrayString<50>,
}

#[program]
mod quasar_processing_instructions {
    use super::*;

    /// Process instruction data: name (String) and height (u32). The name is
    /// parsed but not interpolated into the log messages.
    #[instruction(0)]
    pub fn go_to_park(mut ctx: Ctx<ParkAccountConstraints, GoToParkArgs>) -> Result<()> {
        let name = ctx.data.name;
        instructions::handle_go_to_park(&mut ctx.accounts, &name, ctx.data.height)
    }
}
