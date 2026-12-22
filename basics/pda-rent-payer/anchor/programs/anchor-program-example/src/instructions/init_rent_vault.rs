use crate::errors::RentVaultError;
use crate::state::RentVaultConfig;
use anchor_lang::prelude::*;
use anchor_lang::system_program::{transfer, Transfer};

/// The loader that owns every upgradeable program and its `ProgramData`
/// account.
pub const UPGRADEABLE_LOADER_ID: Address =
    anchor_lang::address!("BPFLoaderUpgradeab1e11111111111111111111111");

/// Layout of a `ProgramData` account: a 4-byte tag, the 8-byte slot of the
/// last deploy, a 1-byte flag saying whether there is an upgrade authority,
/// then the authority's 32-byte address.
const PROGRAM_DATA_TAG: [u8; 4] = [3, 0, 0, 0];
const HAS_UPGRADE_AUTHORITY_OFFSET: usize = 12;
const UPGRADE_AUTHORITY_OFFSET: usize = 13;
const UPGRADE_AUTHORITY_END: usize = UPGRADE_AUTHORITY_OFFSET + 32;

#[derive(Accounts)]
pub struct InitRentVaultAccountConstraints {
    /// Funds the vault and must be the program's upgrade authority.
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
    /// This program's `ProgramData` account, which the loader keeps at the
    /// address derived from the program's address. It stores the program's
    /// upgrade authority.
    /// CHECK: the seeds pin the address; the handler checks the owner and
    /// reads the upgrade authority.
    #[account(
        seeds = [crate::ID.as_ref()],
        bump,
        seeds::program = UPGRADEABLE_LOADER_ID,
    )]
    program_data: UncheckedAccount,
    system_program: Program<System>,
}

// When lamports are transferred to a new address (without and existing account),
// An account owned by the system program is created by default
pub fn handle_init_rent_vault(
    context: &mut Context<InitRentVaultAccountConstraints>,
    fund_lamports: u64,
) -> Result<()> {
    // The vault can only be set up once, and `payer` becomes the one wallet
    // that may spend from it. Only the wallet that can upgrade the program
    // may set it up: that wallet already controls the program's code, so
    // this trusts nobody new. Without this check the first wallet to call
    // would own the vault.
    let program_data = context.accounts.program_data.account();
    require!(
        program_data.owned_by(&UPGRADEABLE_LOADER_ID),
        RentVaultError::NotUpgradeAuthority
    );
    let data = program_data.try_borrow()?;
    require!(
        data.len() >= UPGRADE_AUTHORITY_END
            && data[..PROGRAM_DATA_TAG.len()] == PROGRAM_DATA_TAG
            && data[HAS_UPGRADE_AUTHORITY_OFFSET] == 1
            && data[UPGRADE_AUTHORITY_OFFSET..UPGRADE_AUTHORITY_END]
                == *context.accounts.payer.address().as_ref(),
        RentVaultError::NotUpgradeAuthority
    );
    drop(data);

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
