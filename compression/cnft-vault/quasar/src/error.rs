use quasar_lang::prelude::*;

/// Program errors, numbered from 6000 as in the Anchor twin.
#[error_code]
pub enum VaultError {
    /// Only the vault authority may withdraw cNFTs from the vault.
    #[msg("only the vault authority may withdraw cNFTs from the vault")]
    InvalidWithdrawAuthority,
    /// proof_1_length + proof_2_length must equal the number of proof
    /// accounts supplied.
    #[msg("the proof lengths do not add up to the proof accounts supplied")]
    ProofLengthMismatch,
    /// Only the program's upgrade authority can create the vault.
    #[msg("only the program's upgrade authority can create the vault")]
    NotUpgradeAuthority,
}
