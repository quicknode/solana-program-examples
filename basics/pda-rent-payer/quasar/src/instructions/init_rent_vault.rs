use {
    crate::{error::RentVaultError, state::RentVaultConfig},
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

/// PDA seed marker for the rent-vault account, which holds no data and so
/// is no account kind: `Pda<UncheckedAccount, RentVault>` checks its address.
#[derive(Seeds)]
#[seeds(b"rent_vault")]
pub struct RentVault;

/// Accounts for funding the rent vault PDA.
/// Transfers lamports from the payer to the vault via system program CPI.
/// When lamports are sent to a new address, the system program creates
/// a system-owned account automatically.
#[derive(Accounts)]
pub struct InitRentVaultAccountConstraints {
    /// Funds the vault and must be the program's upgrade authority.
    #[account(mut)]
    pub payer: Signer,
    #[account(mut, seeds)]
    pub rent_vault: Pda<UncheckedAccount, RentVault>,
    /// Records `payer` as the wallet that may spend from the vault. `init`
    /// fails if the account exists, so the vault is set up once.
    #[account(init(payer = payer), seeds())]
    pub rent_vault_config: Pda<Account<RentVaultConfig>>,
    /// This program's `ProgramData` account, which the loader keeps at the
    /// address derived from the program's address. It stores the program's
    /// upgrade authority.
    pub program_data: UncheckedAccount,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
pub fn handle_init_rent_vault(
    accounts: &mut InitRentVaultAccountConstraints,
    fund_lamports: u64,
) -> Result<()> {
    // The vault can only be set up once, and `payer` becomes the one wallet
    // that may spend from it. Only the wallet that can upgrade the program
    // may set it up: that wallet already controls the program's code, so
    // this trusts nobody new. Without this check the first wallet to call
    // would own the vault.
    let (program_data_pda, _) =
        Seeds::new([crate::ID.as_ref()]).canonical(&UPGRADEABLE_LOADER_ID)?;
    if accounts.program_data.address() != &program_data_pda {
        return Err(ProgramError::InvalidSeeds);
    }
    if accounts.program_data.owner() != &UPGRADEABLE_LOADER_ID {
        return Err(ProgramError::IllegalOwner);
    }
    let program_data = accounts.program_data.data();
    let payer_address = accounts.payer.address();
    if program_data.len() < UPGRADE_AUTHORITY_END
        || program_data[..PROGRAM_DATA_TAG.len()] != PROGRAM_DATA_TAG
        || program_data[HAS_UPGRADE_AUTHORITY_OFFSET] != 1
        || &program_data[UPGRADE_AUTHORITY_OFFSET..UPGRADE_AUTHORITY_END] != payer_address.as_ref()
    {
        return Err(RentVaultError::NotUpgradeAuthority.into());
    }

    let config = &mut accounts.rent_vault_config;
    let bump = config.bump();
    config.set_inner(&RentVaultConfig {
        authority: *accounts.payer.address(),
        bump,
    })?;

    accounts
        .system_program
        .transfer(&mut accounts.payer, &mut accounts.rent_vault, fund_lamports)
        .invoke()
}
