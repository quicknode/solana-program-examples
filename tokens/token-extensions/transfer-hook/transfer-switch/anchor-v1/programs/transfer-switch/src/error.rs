use anchor_lang::prelude::*;

#[error_code]
pub enum TransferError {
    #[msg("The token is not currently transferring")]
    IsNotCurrentlyTransferring,

    #[msg("The transfer switch is currently not on")]
    SwitchNotOn,

    #[msg("The transfer switch does not belong to the wallet that owns the tokens")]
    SwitchNotForTokenOwner,

    #[msg("Only the program's upgrade authority can set the first admin")]
    NotUpgradeAuthority,
}
