use quasar_lang::prelude::*;

/// Errors for direct lamport transfers. Quasar 0.2's `#[error_code]` numbers
/// variants from 6000, the same offset Anchor uses for custom errors.
#[error_code]
pub enum TransferSolError {
    /// The runtime only lets a program debit lamports from accounts it
    /// owns, so a payer owned by anyone else must be rejected up front.
    #[msg("the payer is not owned by this program")]
    PayerNotOwnedByProgram,
    /// The payer does not hold `amount` lamports.
    #[msg("the payer does not hold the amount")]
    InsufficientFunds,
    /// Adding `amount` to the recipient balance would overflow a u64.
    #[msg("the recipient's balance would overflow")]
    AmountOverflow,
}

/// Accounts for transferring SOL by directly manipulating lamports.
/// The owner check enforces that the payer is owned by this program,
/// mirroring the Anchor twin's `owner = crate::ID` constraint. The payer must
/// also sign: the program can take lamports from any account it owns, so
/// without a signature anyone could move SOL out of all of them.
///
/// Quasar 0.2 only lets a program take lamports out of an `UncheckedAccount`
/// or an `Account<K>`, not a `Signer`, so the payer is an `UncheckedAccount`
/// and its signature is checked here, before its owner, the order the
/// `Signer` wrapper checked them in. A client marks the payer as a signer
/// itself: the IDL lists it as an ordinary account.
#[derive(Accounts)]
pub struct TransferSolWithProgramAccountConstraints {
    #[account(
        mut,
        check(payer.entry().is_signer() @ ProgramError::MissingRequiredSignature),
        check(payer.owner() == &crate::ID @ TransferSolError::PayerNotOwnedByProgram)
    )]
    pub payer: UncheckedAccount,

    #[account(mut)]
    pub recipient: UncheckedAccount,
}

#[inline(always)]
pub fn handle_transfer_sol_with_program(
    accounts: &mut TransferSolWithProgramAccountConstraints,
    amount: u64,
) -> Result<()> {
    if accounts.payer.lamports() < amount {
        return Err(TransferSolError::InsufficientFunds.into());
    }
    if accounts.recipient.lamports().checked_add(amount).is_none() {
        return Err(TransferSolError::AmountOverflow.into());
    }

    accounts.payer.sub_lamports(amount)?;
    accounts.recipient.add_lamports(amount)
}
