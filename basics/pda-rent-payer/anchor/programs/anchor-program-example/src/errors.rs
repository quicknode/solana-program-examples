use anchor_lang::prelude::*;

#[error_code]
pub enum RentVaultError {
    // Returned by `init_rent_vault` when `payer` is not the program's upgrade
    // authority. The first call fixes the vault's authority for good, so only
    // the wallet that already controls the program's code may make it.
    #[msg("Only the program's upgrade authority can set up the rent vault")]
    NotUpgradeAuthority,
}
