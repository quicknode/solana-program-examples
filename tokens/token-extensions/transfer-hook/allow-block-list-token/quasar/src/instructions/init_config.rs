use quasar_lang::pda::Seeds;
use quasar_lang::prelude::*;
use quasar_lang::sysvar::RentSource;
use solana_msg::sol_log;

use crate::constants::CONFIG_SEED;
use crate::state::{CONFIG_SIZE, write_config};

/// The loader that owns every upgradeable program and its `ProgramData`
/// account.
const UPGRADEABLE_LOADER_ID: Address =
    Address::from_str_const("BPFLoaderUpgradeab1e11111111111111111111111");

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
pub fn handle_init_config(accounts: &mut InitConfigAccountConstraints) -> Result<()> {
    let (config_pda, bump) = Seeds::new([CONFIG_SEED]).canonical(&crate::ID)?;

    if accounts.config.address() != &config_pda {
        return Err(ProgramError::InvalidSeeds);
    }

    // The config names the wallet that controls every allow and block list.
    // Only the wallet that can upgrade the program may create it: that wallet
    // already controls the program's code, so this trusts nobody new. Without
    // this check the first wallet to call would become the authority.
    let (program_data_pda, _) =
        Seeds::new([crate::ID.as_ref()]).canonical(&UPGRADEABLE_LOADER_ID)?;
    if accounts.program_data.address() != &program_data_pda {
        return Err(ProgramError::InvalidSeeds);
    }
    if accounts.program_data.owner() != &UPGRADEABLE_LOADER_ID {
        return Err(ProgramError::IllegalOwner);
    }
    let program_data = accounts.program_data.data();
    let payer_address = *accounts.payer.address();
    if program_data.len() < UPGRADE_AUTHORITY_END
        || program_data[..PROGRAM_DATA_TAG.len()] != PROGRAM_DATA_TAG
        || program_data[HAS_UPGRADE_AUTHORITY_OFFSET] != 1
        || &program_data[UPGRADE_AUTHORITY_OFFSET..UPGRADE_AUTHORITY_END] != payer_address.as_ref()
    {
        sol_log("Only the upgrade authority can create the config");
        return Err(ProgramError::IncorrectAuthority);
    }

    let signer = Seeds::new([CONFIG_SEED]).with_bump(bump);
    quasar_lang::system::create(
        &accounts.system_program,
        &accounts.payer,
        &mut accounts.config,
        CONFIG_SIZE as usize,
        &crate::ID,
        Some(&signer),
        &RentSource::new(None),
    )?;

    write_config(accounts.config.data_mut(), &payer_address, bump);

    sol_log("Config initialized");
    Ok(())
}
