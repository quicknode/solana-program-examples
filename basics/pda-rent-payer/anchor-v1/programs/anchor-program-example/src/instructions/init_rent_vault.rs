use crate::state::RentVaultConfig;
use anchor_lang::prelude::*;
use anchor_lang::system_program::{transfer, Transfer};

#[derive(Accounts)]
pub struct InitRentVaultAccountConstraints<'info> {
    #[account(mut)]
    payer: Signer<'info>,

    #[account(
        mut,
        seeds = [
            b"rent_vault",
        ],
        bump,
    )]
    rent_vault: SystemAccount<'info>,
    /// Records `payer` as the wallet that may spend from the vault. `init`
    /// fails if the account exists, so the vault is set up once.
    #[account(
        init,
        payer = payer,
        seeds = [b"rent_vault_config"],
        bump,
        space = RentVaultConfig::DISCRIMINATOR.len() + RentVaultConfig::INIT_SPACE,
    )]
    rent_vault_config: Account<'info, RentVaultConfig>,
    system_program: Program<'info, System>,
}

// When lamports are transferred to a new address (without and existing account),
// An account owned by the system program is created by default
pub fn handle_init_rent_vault(
    mut context: Context<InitRentVaultAccountConstraints>,
    fund_lamports: u64,
) -> Result<()> {
    context.accounts.rent_vault_config.authority = context.accounts.payer.key();
    context.accounts.rent_vault_config.bump = context.bumps.rent_vault_config;

    transfer(
        CpiContext::new(
            context.accounts.system_program.key(),
            Transfer {
                from: context.accounts.payer.to_account_info(),
                to: context.accounts.rent_vault.to_account_info(),
            },
        ),
        fund_lamports,
    )?;
    Ok(())
}
