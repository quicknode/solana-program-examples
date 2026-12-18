use {
    crate::{error::TransferError, state::AdminConfig},
    anchor_lang::prelude::*,
};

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
pub struct ConfigureAdminAccountConstraints {
    // Bootstrapping the config passes the same address as both `admin` and
    // `new_admin`. Anchor v2 catches aliasing through the borrow each account
    // wrapper takes on the account's data, and `Signer` and `UncheckedAccount`
    // take none, so the two fields may name the same account.
    #[account(mut)]
    pub admin: Signer,

    /// CHECK: the new admin
    #[account(mut)]
    pub new_admin: UncheckedAccount,

    /// To hold the address of the admin that controls switches
    #[account(
        init_if_needed,
        payer=admin,
        space = AdminConfig::DISCRIMINATOR.len() + AdminConfig::INIT_SPACE,
        seeds = [b"admin-config"],
        bump
    )]
    pub admin_config: BorshAccount<AdminConfig>,

    /// This program's `ProgramData` account, which the loader keeps at the
    /// address derived from the program's address. It stores the program's
    /// upgrade authority.
    /// CHECK: the seeds pin the address; `handle_is_admin` checks the owner
    /// and reads the upgrade authority.
    #[account(
        seeds = [crate::ID.as_ref()],
        bump,
        seeds::program = UPGRADEABLE_LOADER_ID,
    )]
    pub program_data: UncheckedAccount,

    pub system_program: Program<System>,
}

pub fn handle_is_admin(accounts: &mut ConfigureAdminAccountConstraints) -> Result<()> {
    // check if we are not creating the account for the first time,
    // ensure it's the admin that is making the change
    //
    if accounts.admin_config.is_initialised {
        // make sure it's the admin
        //
        require_keys_eq!(*accounts.admin.address(), accounts.admin_config.admin,);

        // make sure the admin is not reentering their key
        //
        require_keys_neq!(accounts.admin.address(), accounts.new_admin.address());
    } else {
        // Nobody is admin yet. Only the wallet that can upgrade the program
        // may name the first one: it already controls the program's code, so
        // this trusts nobody new. Without this check the first wallet to call
        // would become admin.
        let program_data = accounts.program_data.account();
        require!(
            program_data.owned_by(&UPGRADEABLE_LOADER_ID),
            TransferError::NotUpgradeAuthority
        );
        let data = program_data.try_borrow()?;
        require!(
            data.len() >= UPGRADE_AUTHORITY_END
                && data[..PROGRAM_DATA_TAG.len()] == PROGRAM_DATA_TAG
                && data[HAS_UPGRADE_AUTHORITY_OFFSET] == 1
                && data[UPGRADE_AUTHORITY_OFFSET..UPGRADE_AUTHORITY_END]
                    == *accounts.admin.address().as_ref(),
            TransferError::NotUpgradeAuthority
        );
    }
    Ok(())
}

pub fn handle_configure_admin(
    accounts: &mut ConfigureAdminAccountConstraints,
    bump: u8,
) -> Result<()> {
    *accounts.admin_config = AdminConfig {
        admin: *accounts.new_admin.address(), // set the admin pubkey that can switch transfers on/off
        is_initialised: true,                 // let us know an admin has been set
        bump,                                 // canonical bump for the admin-config PDA
    };
    Ok(())
}
