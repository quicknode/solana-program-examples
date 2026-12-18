use quasar_lang::prelude::*;

/// Message account with a dynamic-length message field.
/// The account's length follows the message: `init` and `realloc(payer = ..)`
/// grow or shrink it after each write, with the payer settling the rent.
#[account(discriminator = 1)]
pub struct MessageAccount {
    /// The wallet that created the message. Only this wallet may change it.
    pub authority: Address,
    #[max_len(1024)]
    pub message: String,
}
