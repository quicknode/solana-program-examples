use quasar_lang::cpi::Seed;
use quasar_lang::prelude::*;
use quasar_lang::sysvars::Sysvar;

use crate::constants::CONFIG_SEED;
use crate::state::{write_config, CONFIG_SIZE};

/// The loader that owns every upgradeable program and its `ProgramData`
/// account.
const UPGRADEABLE_LOADER_ID: Address = address!("BPFLoaderUpgradeab1e11111111111111111111111");

/// Layout of a `ProgramData` account: a 4-byte tag, the 8-byte slot of the
/// last deploy, a 1-byte flag saying whether there is an upgrade authority,
/// then the authority's 32-byte address.
const PROGRAM_DATA_TAG: [u8; 4] = [3, 0, 0, 0];
const HAS_UPGRADE_AUTHORITY_OFFSET: usize = 12;
const UPGRADE_AUTHORITY_OFFSET: usize = 13;
const UPGRADE_AUTHORITY_END: usize = UPGRADE_AUTHORITY_OFFSET + 32;

#[derive(Accounts)]
pub struct InitConfigAccountConstraints {
    #[account(mut)]
    pub payer: Signer,
    #[account(mut)]
    pub config: UncheckedAccount,
    /// This program's `ProgramData` account, which the loader keeps at the
    /// address derived from the program's address. It stores the program's
    /// upgrade authority.
    pub program_data: UncheckedAccount,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
pub fn handle_init_config(accounts: &mut InitConfigAccountConstraints) -> Result<(), ProgramError> {
    let (config_pda, bump) =
        quasar_lang::pda::try_find_program_address(&[CONFIG_SEED], &crate::ID)?;

    if accounts.config.to_account_view().address() != &config_pda {
        return Err(ProgramError::InvalidSeeds);
    }

    // The config names the wallet that controls every allow and block list.
    // Only the wallet that can upgrade the program may create it: that wallet
    // already controls the program's code, so this trusts nobody new. Without
    // this check the first wallet to call would become the authority.
    let (program_data_pda, _) =
        quasar_lang::pda::try_find_program_address(&[crate::ID.as_ref()], &UPGRADEABLE_LOADER_ID)?;
    let program_data_view = accounts.program_data.to_account_view();
    if program_data_view.address() != &program_data_pda {
        return Err(ProgramError::InvalidSeeds);
    }
    if !program_data_view.owned_by(&UPGRADEABLE_LOADER_ID) {
        return Err(ProgramError::IllegalOwner);
    }
    let program_data = program_data_view.try_borrow()?;
    let payer_address = accounts.payer.to_account_view().address();
    if program_data.len() < UPGRADE_AUTHORITY_END
        || program_data[..PROGRAM_DATA_TAG.len()] != PROGRAM_DATA_TAG
        || program_data[HAS_UPGRADE_AUTHORITY_OFFSET] != 1
        || &program_data[UPGRADE_AUTHORITY_OFFSET..UPGRADE_AUTHORITY_END] != payer_address.as_ref()
    {
        log("Only the upgrade authority can create the config");
        return Err(ProgramError::IncorrectAuthority);
    }
    drop(program_data);

    let lamports = Rent::get()?.try_minimum_balance(CONFIG_SIZE as usize)?;
    let bump_bytes = [bump];
    let seeds = [Seed::from(CONFIG_SEED), Seed::from(&bump_bytes as &[u8])];

    accounts
        .system_program
        .create_account(
            &accounts.payer,
            &accounts.config,
            lamports,
            CONFIG_SIZE,
            &crate::ID,
        )
        .invoke_signed(&seeds)?;

    let view = unsafe { &mut *(&mut accounts.config as *mut UncheckedAccount as *mut AccountView) };
    let mut data = view.try_borrow_mut()?;

    write_config(&mut data, accounts.payer.to_account_view().address(), bump);

    log("Config initialized");
    Ok(())
}
