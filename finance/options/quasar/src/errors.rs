use quasar_lang::prelude::*;

/// Program errors. `#[error_code]` numbers the variants from 6000, the
/// Anchor-compatible offset, so the two builds report the same numbers.
#[error_code]
pub enum OptionsError {
    /// Market or option parameter is outside the allowed range.
    InvalidParameter,
    /// Option expiry must be in the future.
    ExpiryInPast,
    /// Arithmetic overflow.
    MathOverflow,
    /// Option is not listed for sale: it has been sold or exercised.
    OptionNotListed,
    /// Option has expired: it can no longer be bought or exercised.
    OptionExpired,
    /// Option has no holder: it is unsold or already exercised.
    OptionNotHeld,
    /// Option has not expired: the holder may still exercise it.
    OptionNotExpired,
    /// Option has not been exercised: there are no proceeds to collect.
    OptionNotExercised,
    /// No fees are available to collect.
    NothingToCollect,
    /// Vault balance would fall below what the market owes.
    CustodyInvariantViolated,
    /// Option terms differ from the terms the buyer agreed to.
    OptionTermsChanged,
    // Never returned: this build takes Classic Token Program tokens only, so
    // no token can carry a transfer fee. `#[error_code]` numbers variants by
    // position and takes no explicit codes, so this variant holds 6011, the
    // code the Anchor builds give it, and `NotUpgradeAuthority` keeps 6012
    // in every build.
    /// Tokens with a transfer fee are not supported.
    TransferFeeNotSupported,
    // Returned by `initialize_market` when `admin` is not the program's
    // upgrade authority.
    /// Only the program's upgrade authority can create a market.
    NotUpgradeAuthority,
}
