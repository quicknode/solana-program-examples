use {crate::state::User, quasar_lang::prelude::*};

/// Accounts for closing a user account.
/// The `seeds(user)` check binds `user_account` to the signer's own PDA:
/// without it, anyone could pass someone else's user account and pocket its
/// rent. The `close(to = user)` attribute mirrors Anchor's `close = user`:
/// once the handler succeeds, Quasar drains the lamports to the destination,
/// empties the data and reassigns the owner to the system program.
#[derive(Accounts)]
pub struct CloseUserAccountConstraints {
    #[account(mut)]
    pub user: Signer,

    #[account(mut, close(to = user), seeds(user))]
    pub user_account: Pda<Account<User>>,
}

#[inline(always)]
pub fn handle_close_user(_accounts: &mut CloseUserAccountConstraints) -> Result<()> {
    Ok(())
}
