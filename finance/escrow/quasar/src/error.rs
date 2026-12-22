use quasar_lang::prelude::*;

// Quasar 0.2's #[error_code] numbers variants from 6000, the conventional
// Anchor-compatible offset, so `ZeroAmount` is 6000 and `OfferTermsChanged`
// 6001, as before.
#[error_code]
pub enum EscrowError {
    /// The offer puts zero tokens on one side, so nobody could take it fairly.
    #[msg("the offer puts zero tokens on one side")]
    ZeroAmount,
    /// The offer pays less token A, or wants more token B, than the taker
    /// agreed to: the maker re-made the offer at worse terms after the taker
    /// signed.
    #[msg("the offer's terms changed after the taker signed")]
    OfferTermsChanged,
}
