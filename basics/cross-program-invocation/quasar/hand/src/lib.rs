#![no_std]

use quasar_lang::{prelude::*, wrapper::ProgramId, zeropod::ArrayString};

pub mod instructions;
pub use instructions::PullLeverAccountConstraints;

declare_id!("Bi5N7SUQhpGknVcqPTzdFFVueQoxoUu8YTLz75J6fT8A");

/// The lever program's ID - used to verify the correct program is passed.
pub const LEVER_PROGRAM_ID: Address =
    Address::from_str_const("E64FVeubGC4NPNF2UBJYX4AkrVowf74fRJD9q6YhwstN");

/// Marker type for the lever program, implementing `ProgramId` so it can be
/// used with `Program<LeverProgram>` in the accounts struct.
pub struct LeverProgram;

impl ProgramId for LeverProgram {
    const ID: Address = LEVER_PROGRAM_ID;
}

/// The `pull_lever` instruction's data: who is pulling the lever.
/// Instruction data has one size in Quasar 0.2, so the name is a `u32`
/// length followed by all 50 bytes of room.
#[derive(InstructionData)]
pub struct PullLeverArgs {
    pub name: ArrayString<50>,
}

#[program]
mod quasar_hand {
    use super::*;

    /// Pull the lever by invoking the lever program's switch_power via CPI.
    #[instruction(0)]
    pub fn pull_lever(mut ctx: Ctx<PullLeverAccountConstraints, PullLeverArgs>) -> Result<()> {
        let name = ctx.data.name;
        instructions::handle_pull_lever(&mut ctx.accounts, &name)
    }
}
