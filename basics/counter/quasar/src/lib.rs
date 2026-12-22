#![no_std]

use quasar_lang::prelude::*;

mod error;
pub mod instructions;
pub use instructions::{IncrementAccountConstraints, InitializeCounterAccountConstraints};
pub mod state;
pub use state::*;

declare_id!("BmDHboaj1kBUoinJKKSRqKfMeRKJqQqEbUj1VgzeQe4A");

#[program]
mod quasar_counter {
    use super::*;

    #[instruction(0)]
    pub fn initialize_counter(mut ctx: Ctx<InitializeCounterAccountConstraints>) -> Result<()> {
        instructions::handle_initialize_counter(&mut ctx.accounts)
    }

    #[instruction(1)]
    pub fn increment(mut ctx: Ctx<IncrementAccountConstraints>) -> Result<()> {
        instructions::handle_increment(&mut ctx.accounts)
    }
}
