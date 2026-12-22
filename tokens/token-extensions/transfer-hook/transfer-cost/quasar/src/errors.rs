use quasar_lang::prelude::*;

/// The codes match the Anchor versions of this program, so a client reads the
/// same number from either. Quasar numbers the variants from 6000, so the
/// first is the Anchor versions' `AmountTooBig`, which neither version
/// returns.
#[error_code]
pub enum TransferError {
    /// Unused: it keeps the codes below the same as the Anchor versions'.
    AmountTooBig,
    /// The source token account is not in the middle of a transfer (6001).
    IsNotCurrentlyTransferring,
    /// The mint's transfer hook is not this program (6002).
    MintDoesNotUseThisHook,
    /// The transfer counter would overflow (6003).
    CounterOverflow,
    /// The mint passed as the fee token is not wrapped SOL (6004).
    FeeTokenIsNotWrappedSol,
}
