use {
    crate::{error::TransferError, state::AdminConfig},
    anchor_lang::{prelude::*, solana_program::bpf_loader_upgradeable},
};

#[derive(Accounts)]
pub struct ConfigureAdminAccountConstraints<'info> {
    #[account(mut)]
    pub admin: Signer<'info>,

    /// CHECK: the new admin
    #[account(mut)]
    pub new_admin: UncheckedAccount<'info>,

    /// To hold the address of the admin that controls switches
    #[account(
        init_if_needed,
        payer=admin,
        space = AdminConfig::DISCRIMINATOR.len() + AdminConfig::INIT_SPACE,
        seeds = [b"admin-config"],
        bump
    )]
    pub admin_config: Account<'info, AdminConfig>,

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

pub fn handle_is_admin(accounts: &mut ConfigureAdminAccountConstraints) -> Result<()> {
    // check if we are not creating the account for the first time,
    // ensure it's the admin that is making the change
    //
    if accounts.admin_config.is_initialised {
        // make sure it's the admin
        //
        require_keys_eq!(accounts.admin.key(), accounts.admin_config.admin,);

        // make sure the admin is not reentering their key
        //
        require_keys_neq!(accounts.admin.key(), accounts.new_admin.key());
    } else {
        // Nobody is admin yet. Only the wallet that can upgrade the program
        // may name the first one: it already controls the program's code, so
        // this trusts nobody new. Without this check the first wallet to call
        // would become admin.
        require!(
            accounts.program_data.upgrade_authority_address == Some(accounts.admin.key()),
            TransferError::NotUpgradeAuthority
        );
    }
    Ok(())
}

pub fn handle_configure_admin(
    accounts: &mut ConfigureAdminAccountConstraints,
    bump: u8,
) -> Result<()> {
    accounts.admin_config.set_inner(AdminConfig {
        admin: accounts.new_admin.key(), // set the admin pubkey that can switch transfers on/off
        is_initialised: true,            // let us know an admin has been set
        bump,                            // canonical bump for the admin-config PDA
    });
    Ok(())
}
