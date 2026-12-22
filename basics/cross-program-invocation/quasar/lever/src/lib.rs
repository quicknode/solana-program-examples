#![no_std]

use quasar_lang::{prelude::*, zeropod::ArrayString};

pub mod instructions;
pub use instructions::{InitializeLeverAccountConstraints, SwitchPowerAccountConstraints};
pub mod state;
pub use state::*;

declare_id!("E64FVeubGC4NPNF2UBJYX4AkrVowf74fRJD9q6YhwstN");

/// The `switch_power` instruction's data: who is pulling the lever.
/// Instruction data has one size in Quasar 0.2, so the name is a `u32`
/// length followed by all 50 bytes of room.
#[derive(InstructionData)]
pub struct SwitchPowerArgs {
    pub name: ArrayString<50>,
}

#[program]
mod quasar_lever {
    use super::*;

    /// Initialize the power status account (off by default).
    #[instruction(0)]
    pub fn initialize(mut ctx: Ctx<InitializeLeverAccountConstraints>) -> Result<()> {
        instructions::handle_initialize(&mut ctx.accounts)
    }

    /// Toggle the power switch. Logs who is pulling the lever.
    #[instruction(1)]
    pub fn switch_power(
        mut ctx: Ctx<SwitchPowerAccountConstraints, SwitchPowerArgs>,
    ) -> Result<()> {
        let name = ctx.data.name;
        instructions::handle_switch_power(&mut ctx.accounts, &name)
    }
}
