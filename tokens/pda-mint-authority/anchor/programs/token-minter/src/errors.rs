use anchor_lang::prelude::*;

#[error_code]
pub enum TokenMinterError {
    // Returned by `create_token` when the payer is not the program's upgrade
    // authority. The token's name, symbol and URI are set once, so only the
    // wallet that already controls the program's code may choose them.
    #[msg("Only the program's upgrade authority can create the token")]
    NotUpgradeAuthority,
}
