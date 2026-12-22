use quasar_lang::prelude::*;

#[error_code]
pub enum RentVaultError {
    /// `init_rent_vault` was called by a wallet that is not the program's
    /// upgrade authority. The first call fixes the vault's authority for
    /// good, so only the wallet that already controls the program's code may
    /// make it.
    // 6000 is the conventional Anchor-compatible starting offset for
    // program-specific error codes (Quasar's #[error_code] starts at 0
    // unless told otherwise; framework errors occupy 3000+).
    NotUpgradeAuthority = 6000,
}
