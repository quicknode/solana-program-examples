use quasar_lang::prelude::*;

/// How many times one token has been transferred. Each mint that uses this
/// hook has its own counter, so any number of tokens can share one deployed
/// copy of the program.
#[account(discriminator = 1, set_inner)]
#[seeds(b"counter", mint: Address)]
pub struct Counter {
    /// A `u64` cannot fill up in practice. A count that could would make the
    /// hook fail, and with it every transfer of the token.
    pub count: u64,
    pub bump: u8,
}

/// The PDA the hook signs as to collect the fee. Every holder approves it to
/// spend their wrapped SOL. One delegate serves every mint that uses this
/// hook, so a holder approves it once.
#[derive(Seeds)]
#[seeds(b"delegate")]
pub struct DelegatePda;

/// The address at which the Token Extensions Program looks for a mint's list
/// of extra accounts: these seeds, under the mint's transfer hook program.
#[derive(Seeds)]
#[seeds(b"extra-account-metas", mint: Address)]
pub struct ExtraAccountMetaListPda;
