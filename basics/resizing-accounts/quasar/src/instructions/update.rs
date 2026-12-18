use {crate::state::MessageAccount, quasar_lang::prelude::*};

/// Accounts for updating a message account.
/// `realloc(payer = authority)` resizes the account to the new message after
/// the handler: the authority pays for growth and receives the rent freed
/// when the message shrinks.
#[derive(Accounts)]
pub struct UpdateAccountConstraints {
    /// The wallet stored on the message account. It pays for growth and
    /// receives the rent freed when the message shrinks.
    #[account(mut)]
    pub authority: Signer,
    #[account(mut, has_one(authority), realloc(payer = authority))]
    pub message_account: Account<MessageAccount>,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
pub fn handle_update(accounts: &mut UpdateAccountConstraints, message: &str) -> Result<()> {
    accounts.message_account.set_message(message)?;
    Ok(())
}
