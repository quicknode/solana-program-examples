use {
    crate::{instructions::init_rent_vault::RentVault, state::RentVaultConfig},
    quasar_lang::{prelude::*, system, sysvar::RentSource},
};

/// Accounts for creating a new account funded by the rent vault PDA.
/// The rent vault signs the create_account CPI via PDA seeds.
#[derive(Accounts)]
pub struct CreateNewAccountAccountConstraints {
    /// The wallet that set up the vault. Without this signature anyone could
    /// have the vault pay for an account they control, then move the lamports
    /// out of it.
    pub authority: Signer,
    #[account(mut)]
    pub new_account: Signer,
    #[account(mut, seeds)]
    pub rent_vault: Pda<UncheckedAccount, RentVault>,
    #[account(seeds, has_one(authority))]
    pub rent_vault_config: Pda<Account<RentVaultConfig>>,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
pub fn handle_create_new_account(accounts: &mut CreateNewAccountAccountConstraints) -> Result<()> {
    // PDA signer seeds: ["rent_vault", bump].
    let signer = RentVault::seeds().with_bump(accounts.rent_vault.bump());

    // `system::create` reads the rent sysvar and has the vault fund the new
    // account with the rent-exempt minimum for zero bytes of data.
    let system_program_address = Address::default();
    system::create(
        &accounts.system_program,
        &accounts.rent_vault,
        &mut accounts.new_account,
        0,
        &system_program_address,
        Some(&signer),
        &RentSource::new(None),
    )
}
