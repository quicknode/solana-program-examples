use {
    crate::state::Vault,
    quasar_lang::{pda::Seeds, prelude::*},
};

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
pub struct InitializeVaultAccountConstraints {
    #[account(mut)]
    pub authority: Signer,

    #[account(init(payer = authority), seeds())]
    pub vault: Pda<Account<Vault>>,

    /// This program's `ProgramData` account, which the loader keeps at the
    /// address derived from the program's address. It stores the program's
    /// upgrade authority.
    pub program_data: UncheckedAccount,

    pub system_program: Program<SystemProgram>,
}

pub fn handle_initialize_vault(accounts: &mut InitializeVaultAccountConstraints) -> Result<()> {
    // The vault's authority can withdraw every cNFT the vault holds, and the
    // vault can only be created once. Only the wallet that can upgrade the
    // program may create it: that wallet already controls the program's code,
    // so this trusts nobody new. Without this check the first wallet to call
    // would become the authority.
    let (program_data_pda, _) =
        Seeds::new([crate::ID.as_ref()]).canonical(&UPGRADEABLE_LOADER_ID)?;
    let program_data = &accounts.program_data;
    if program_data.address() != &program_data_pda {
        return Err(ProgramError::InvalidSeeds);
    }
    if program_data.owner() != &UPGRADEABLE_LOADER_ID {
        return Err(ProgramError::IllegalOwner);
    }
    let data = program_data.data();
    let authority_address = accounts.authority.address();
    if data.len() < UPGRADE_AUTHORITY_END
        || data[..PROGRAM_DATA_TAG.len()] != PROGRAM_DATA_TAG
        || data[HAS_UPGRADE_AUTHORITY_OFFSET] != 1
        || &data[UPGRADE_AUTHORITY_OFFSET..UPGRADE_AUTHORITY_END] != authority_address.as_ref()
    {
        return Err(crate::error::VaultError::NotUpgradeAuthority.into());
    }

    let vault = &mut accounts.vault;
    vault.set_inner(&Vault {
        authority: *accounts.authority.address(),
        bump: vault.bump(),
    })?;
    Ok(())
}
