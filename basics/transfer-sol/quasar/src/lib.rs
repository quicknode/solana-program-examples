#![no_std]

use quasar_lang::prelude::*;

pub mod instructions;
pub use instructions::{
    TransferSolError, TransferSolWithCpiAccountConstraints,
    TransferSolWithProgramAccountConstraints,
};

declare_id!("4fQVnLWKKKYxtxgGn7Haw8v2g2Hzbu8K61JvWKvqAi7W");

/// The lamports to move.
#[derive(InstructionData)]
pub struct TransferArgs {
    pub amount: u64,
}

#[program]
mod quasar_transfer_sol {
    use super::*;

    /// Transfer SOL from payer to recipient via system program CPI.
    #[instruction(0)]
    pub fn transfer_sol_with_cpi(
        mut ctx: Ctx<TransferSolWithCpiAccountConstraints, TransferArgs>,
    ) -> Result<()> {
        instructions::handle_transfer_sol_with_cpi(&mut ctx.accounts, ctx.data.amount)
    }

    /// Transfer SOL by directly manipulating lamports.
    /// The payer account must be owned by this program.
    #[instruction(1)]
    pub fn transfer_sol_with_program(
        mut ctx: Ctx<TransferSolWithProgramAccountConstraints, TransferArgs>,
    ) -> Result<()> {
        instructions::handle_transfer_sol_with_program(&mut ctx.accounts, ctx.data.amount)
    }
}
