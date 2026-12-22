use crate::errors::RentVaultError;
use crate::state::RentVaultConfig;
use anchor_lang::prelude::*;
use anchor_lang::solana_program::bpf_loader_upgradeable;
use anchor_lang::system_program::{transfer, Transfer};

#[derive(Accounts)]
pub struct InitRentVaultAccountConstraints<'info> {
    /// Funds the vault and must be the program's upgrade authority.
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
    /// This program's `ProgramData` account, which the loader keeps at the
    /// address derived from the program's address. It stores the program's
    /// upgrade authority.
    #[account(
        seeds = [crate::ID.as_ref()],
        bump,
        seeds::program = bpf_loader_upgradeable::ID,
    )]
    program_data: Account<'info, ProgramData>,
    system_program: Program<'info, System>,
}

// When lamports are transferred to a new address (without and existing account),
// An account owned by the system program is created by default
pub fn handle_init_rent_vault(
    context: Context<InitRentVaultAccountConstraints>,
    fund_lamports: u64,
) -> Result<()> {
    // The vault can only be set up once, and `payer` becomes the one wallet
    // that may spend from it. Only the wallet that can upgrade the program
    // may set it up: that wallet already controls the program's code, so
    // this trusts nobody new. Without this check the first wallet to call
    // would own the vault.
    require!(
        context.accounts.program_data.upgrade_authority_address
            == Some(context.accounts.payer.key()),
        RentVaultError::NotUpgradeAuthority
    );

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
