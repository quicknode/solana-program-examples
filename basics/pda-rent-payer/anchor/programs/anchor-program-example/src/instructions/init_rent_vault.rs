use crate::state::RentVaultConfig;
use anchor_lang::prelude::*;
use anchor_lang::system_program::{transfer, Transfer};

#[derive(Accounts)]
pub struct InitRentVaultAccountConstraints {
    #[account(mut)]
    payer: Signer,

    #[account(
        mut,
        seeds = [
            b"rent_vault",
        ],
        bump,
    )]
    rent_vault: SystemAccount,
    /// Records `payer` as the wallet that may spend from the vault. `init`
    /// fails if the account exists, so the vault is set up once.
    #[account(
        init,
        payer = payer,
        seeds = [b"rent_vault_config"],
        bump,
        space = RentVaultConfig::DISCRIMINATOR.len() + RentVaultConfig::INIT_SPACE,
    )]
    rent_vault_config: BorshAccount<RentVaultConfig>,
    system_program: Program<System>,
}

// When lamports are transferred to a new address (without and existing account),
// An account owned by the system program is created by default
pub fn handle_init_rent_vault(
    context: &mut Context<InitRentVaultAccountConstraints>,
    fund_lamports: u64,
) -> Result<()> {
    context.accounts.rent_vault_config.authority = *context.accounts.payer.address();
    context.accounts.rent_vault_config.bump = context.bumps.rent_vault_config;

    transfer(
        CpiContext::<_, 2>::new(
            context.accounts.system_program.address(),
            Transfer {
                from: context.accounts.payer.cpi_handle_mut(),
                to: context.accounts.rent_vault.cpi_handle_mut(),
            },
        ),
        fund_lamports,
    )?;
    Ok(())
}
