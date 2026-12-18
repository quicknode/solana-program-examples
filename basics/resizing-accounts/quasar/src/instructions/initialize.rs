use {crate::state::MessageAccount, quasar_lang::prelude::*};

/// Accounts for initialising a new message account.
/// The message_account is a random keypair (not a PDA) - same as the Anchor version.
/// `init` creates it at its capacity; after the handler its length follows
/// the message, and the payer gets back the rent the unused room held.
#[derive(Accounts)]
pub struct InitializeAccountConstraints {
    #[account(mut)]
    pub payer: Signer,
    #[account(init(payer = payer))]
    pub message_account: Account<MessageAccount>,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
pub fn handle_initialize(accounts: &mut InitializeAccountConstraints, message: &str) -> Result<()> {
    let authority = *accounts.payer.address();
    accounts.message_account.set_authority(authority)?;
    accounts.message_account.set_message(message)?;
    Ok(())
}
