use quasar_lang::prelude::*;

#[error_code]
pub enum CounterError {
    // Quasar 0.2's #[error_code] numbers variants from 6000, the
    // conventional Anchor-compatible offset, so this is error 6000.
    #[msg("the counter is at u64::MAX and cannot be incremented further")]
    MathOverflow,
}
