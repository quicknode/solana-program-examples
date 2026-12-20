use anchor_lang::prelude::*;
use anchor_lang::solana_program::bpf_loader_upgradeable;

use crate::error::VaultError;
use crate::state::{Vault, VAULT_SEED};

#[derive(Accounts)]
pub struct InitializeVaultAccountConstraints<'info> {
    #[account(mut)]
    pub authority: Signer<'info>,

    #[account(
        init,
        payer = authority,
        space = Vault::DISCRIMINATOR.len() + Vault::INIT_SPACE,
        seeds = [VAULT_SEED],
        bump,
    )]
    pub vault: Account<'info, Vault>,

    /// This program's `ProgramData` account, which the loader keeps at the
    /// address derived from the program's address. It stores the program's
    /// upgrade authority.
    #[account(
        seeds = [crate::ID.as_ref()],
        bump,
        seeds::program = bpf_loader_upgradeable::ID,
    )]
    pub program_data: Account<'info, ProgramData>,

    pub system_program: Program<'info, System>,
}

pub fn handler(context: Context<InitializeVaultAccountConstraints>) -> Result<()> {
    // The vault's authority can withdraw every cNFT the vault holds, and the
    // vault can only be created once. Only the wallet that can upgrade the
    // program may create it: that wallet already controls the program's code,
    // so this trusts nobody new. Without this check the first wallet to call
    // would become the authority.
    require!(
        context.accounts.program_data.upgrade_authority_address
            == Some(context.accounts.authority.key()),
        VaultError::NotUpgradeAuthority
    );

    let vault = &mut context.accounts.vault;
    vault.authority = context.accounts.authority.key();
    vault.bump = context.bumps.vault;
    Ok(())
}
