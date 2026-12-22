#![cfg_attr(not(test), no_std)]

use quasar_lang::prelude::*;

pub mod error;
pub mod instructions;
pub mod state;
use instructions::*;
#[cfg(test)]
mod tests;

declare_id!("7Hm9nsYVuBZ9rf8z9AMUHreZRv8Q4vLhqwdVTCawRZtA");

#[program]
mod quasar_pda_rent_payer {
    use super::*;

    /// Set up the PDA "rent vault": record the payer as its authority and
    /// fund it by transferring lamports from the payer.
    #[instruction(discriminator = 0)]
    pub fn init_rent_vault(
        ctx: Ctx<InitRentVaultAccountConstraints>,
        fund_lamports: u64,
    ) -> Result<(), ProgramError> {
        instructions::handle_init_rent_vault(&mut ctx.accounts, &ctx.bumps, fund_lamports)
    }

    /// Create a new account using the rent vault PDA as the funding source.
    /// The vault signs the CPI via PDA seeds. Only the vault's authority may
    /// call this.
    #[instruction(discriminator = 1)]
    pub fn create_new_account(
        ctx: Ctx<CreateNewAccountAccountConstraints>,
    ) -> Result<(), ProgramError> {
        instructions::handle_create_new_account(&mut ctx.accounts, ctx.bumps.rent_vault)
    }
}
