#![no_std]

use quasar_lang::prelude::*;

pub mod instructions;
pub use instructions::HelloAccountConstraints;

declare_id!("2phbC62wekpw95XuBk4i1KX4uA8zBUWmYbiTMhicSuBV");

#[program]
mod quasar_hello_solana {
    use super::*;

    #[instruction(0)]
    pub fn hello(mut ctx: Ctx<HelloAccountConstraints>) -> Result<()> {
        instructions::handle_hello(&mut ctx.accounts)
    }
}
