use quasar_lang::prelude::*;

/// User account with a dynamic name field.
/// Fixed fields (bump, user) must precede dynamic fields (name).
#[account(discriminator = 1)]
#[seeds(b"USER", user: Address)]
pub struct User {
    pub bump: u8,
    pub user: Address,
    #[max_len(50)]
    pub name: String,
}
