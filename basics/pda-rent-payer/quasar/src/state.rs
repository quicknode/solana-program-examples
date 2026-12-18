use quasar_lang::prelude::*;

/// Records which wallet may spend from the rent vault. The vault itself is a
/// System Program account with no data, so the authority lives here.
#[account(discriminator = 1, set_inner)]
#[seeds(b"rent_vault_config")]
pub struct RentVaultConfig {
    /// The wallet that set up and funded the vault. Only this wallet may have
    /// the vault pay rent for a new account.
    pub authority: Address,
    /// Canonical bump for this PDA.
    pub bump: u8,
}
