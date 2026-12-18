#![no_std]

use quasar_lang::prelude::*;

pub mod error;
pub mod instructions;
pub mod state;
pub use instructions::{
    CreateNewAccountAccountConstraints, InitRentVaultAccountConstraints, RentVault,
};
pub use state::*;

declare_id!("7Hm9nsYVuBZ9rf8z9AMUHreZRv8Q4vLhqwdVTCawRZtA");

/// The lamports to move into the vault.
#[derive(InstructionData)]
pub struct InitRentVaultArgs {
    pub fund_lamports: u64,
}

#[program]
mod quasar_pda_rent_payer {
    use super::*;

    /// Set up the PDA "rent vault": record the payer as its authority and
    /// fund it by transferring lamports from the payer.
    #[instruction(0)]
    pub fn init_rent_vault(
        mut ctx: Ctx<InitRentVaultAccountConstraints, InitRentVaultArgs>,
    ) -> Result<()> {
        instructions::handle_init_rent_vault(&mut ctx.accounts, ctx.data.fund_lamports)
    }

    /// Create a new account using the rent vault PDA as the funding source.
    /// The vault signs the CPI via PDA seeds. Only the vault's authority may
    /// call this.
    #[instruction(1)]
    pub fn create_new_account(mut ctx: Ctx<CreateNewAccountAccountConstraints>) -> Result<()> {
        instructions::handle_create_new_account(&mut ctx.accounts)
    }
}
