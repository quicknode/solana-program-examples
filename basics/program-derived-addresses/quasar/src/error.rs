use quasar_lang::prelude::*;

#[error_code]
pub enum PageVisitsError {
    // Quasar 0.2's #[error_code] numbers variants from 6000, the
    // conventional Anchor-compatible offset, so this is error 6000.
    #[msg("the visit count is at its maximum and cannot be incremented further")]
    MathOverflow,
}
