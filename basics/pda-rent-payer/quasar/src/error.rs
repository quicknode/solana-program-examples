use quasar_lang::prelude::*;

// Quasar 0.2's #[error_code] numbers variants from 6000, the conventional
// Anchor-compatible offset, so `NotUpgradeAuthority` is 6000.
#[error_code]
pub enum RentVaultError {
    /// `init_rent_vault` was called by a wallet that is not the program's
    /// upgrade authority. The first call fixes the vault's authority for
    /// good, so only the wallet that already controls the program's code may
    /// make it.
    NotUpgradeAuthority,
}
