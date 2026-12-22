use quasar_lang::prelude::*;

/// The codes match the Anchor versions of this program, so a client reads the
/// same number from either. 6000 is their `AmountTooBig`, which neither
/// version returns.
#[error_code]
pub enum TransferError {
    /// The source token account is not in the middle of a transfer.
    IsNotCurrentlyTransferring = 6001,
    /// The mint's transfer hook is not this program.
    MintDoesNotUseThisHook = 6002,
    /// The transfer counter would overflow.
    CounterOverflow = 6003,
    /// The mint passed as the fee token is not wrapped SOL.
    FeeTokenIsNotWrappedSol = 6004,
}
