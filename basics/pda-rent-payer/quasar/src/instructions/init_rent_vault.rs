use {
    crate::state::{RentVaultConfig, RentVaultConfigInner},
    quasar_lang::prelude::*,
};

/// PDA seed marker for the rent-vault account. Quasar's derive grammar
/// (`address = <expr>`) needs a `Seeds` impl to validate the address;
/// inline `seeds = [b"rent_vault"]` is not accepted.
#[derive(Seeds)]
#[seeds(b"rent_vault")]
pub struct RentVault;

/// Accounts for funding the rent vault PDA.
/// Transfers lamports from the payer to the vault via system program CPI.
/// When lamports are sent to a new address, the system program creates
/// a system-owned account automatically.
#[derive(Accounts)]
pub struct InitRentVaultAccountConstraints {
    #[account(mut)]
    pub payer: Signer,
    #[account(mut, address = RentVault::seeds())]
    pub rent_vault: UncheckedAccount,
    /// Records `payer` as the wallet that may spend from the vault. `init`
    /// fails if the account exists, so the vault is set up once.
    #[account(mut, init, payer = payer, address = RentVaultConfig::seeds())]
    pub rent_vault_config: Account<RentVaultConfig>,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
pub fn handle_init_rent_vault(
    accounts: &mut InitRentVaultAccountConstraints,
    bumps: &InitRentVaultAccountConstraintsBumps,
    fund_lamports: u64,
) -> Result<(), ProgramError> {
    accounts.rent_vault_config.set_inner(RentVaultConfigInner {
        authority: *accounts.payer.address(),
        bump: bumps.rent_vault_config,
    });

    accounts
        .system_program
        .transfer(&accounts.payer, &accounts.rent_vault, fund_lamports)
        .invoke()
}
