#![no_std]

use quasar_lang::prelude::*;

mod error;
pub mod instructions;
pub use instructions::{CreatePageVisitsAccountConstraints, IncrementPageVisitsAccountConstraints};
pub mod state;
pub use state::*;

declare_id!("oCCQRZyAbVxujyd8m57MPmDzZDmy2FoKW4ULS7KofCE");

#[program]
mod quasar_program_derived_addresses {
    use super::*;

    /// Create a PDA-based page visits counter for the payer.
    #[instruction(0)]
    pub fn create_page_visits(mut ctx: Ctx<CreatePageVisitsAccountConstraints>) -> Result<()> {
        instructions::handle_create_page_visits(&mut ctx.accounts)
    }

    /// Increment the page visits counter.
    #[instruction(1)]
    pub fn increment_page_visits(
        mut ctx: Ctx<IncrementPageVisitsAccountConstraints>,
    ) -> Result<()> {
        instructions::handle_increment_page_visits(&mut ctx.accounts)
    }
}
