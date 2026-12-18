#![no_std]

use quasar_lang::{prelude::*, zeropod::ArrayString};

pub mod instructions;
pub use instructions::SetFavoritesAccountConstraints;
pub mod state;
pub use state::*;

declare_id!("ww9C83noARSQVBnqmCUmaVdbJjmiwcV9j2LkXYMoUCV");

/// The `set_favorites` instruction's data. Instruction data has one size in
/// Quasar 0.2, so the color is a `u32` length followed by all 50 bytes of
/// room.
#[derive(InstructionData)]
pub struct SetFavoritesArgs {
    pub number: u64,
    pub color: ArrayString<50>,
}

#[program]
mod quasar_favorites {
    use super::*;

    /// Set the user's favourite number and colour.
    ///
    /// The Anchor version also takes `hobbies: Vec<String>`, but Quasar doesn't
    /// support nested dynamic types. See state.rs for details.
    #[instruction(0)]
    pub fn set_favorites(
        mut ctx: Ctx<SetFavoritesAccountConstraints, SetFavoritesArgs>,
    ) -> Result<()> {
        let color = ctx.data.color;
        instructions::handle_set_favorites(&mut ctx.accounts, ctx.data.number, &color)
    }
}
