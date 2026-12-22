//! A call whose last accounts are a Merkle proof, one account per node.

use quasar_lang::{
    cpi::{Cpi, CpiAccount},
    prelude::*,
    wrapper::Callee,
};

/// The most proof nodes a call passes on. Concurrent Merkle trees go to depth
/// 30, but the proof a call needs is the depth less the canopy, typically 14
/// to 20 nodes. Proof accounts past this many are ignored.
pub const MAX_PROOF_NODES: usize = 24;

/// Calls `program` with `accounts`, then each account of `proof` read-only,
/// and `data`. Every entry of `proof` is `Some`.
///
/// Quasar 0.2.0's `Cpi` takes a fixed number of accounts, chosen when
/// compiling, so this picks the call of the exact size for the proof's
/// length: one per length up to `MAX_PROOF_NODES`.
pub fn invoke_with_proof<'a, C: Callee, const D: usize>(
    program: &'a C,
    accounts: [CpiAccount<'a>; FIXED_ACCOUNTS],
    proof: &'a [Option<UncheckedAccount>],
    data: [u8; D],
) -> Result<()> {
    macro_rules! sized {
        ($($total:literal)*) => {
            match FIXED_ACCOUNTS + proof.iter().flatten().count() {
                $($total => call::<C, $total, D>(program, accounts, proof, data),)*
                _ => Err(ProgramError::InvalidArgument),
            }
        };
    }
    sized!(7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31)
}

/// The accounts every call names before the proof.
const FIXED_ACCOUNTS: usize = 7;

const _: () = assert!(FIXED_ACCOUNTS + MAX_PROOF_NODES == 31);

/// The call with exactly `N` accounts: `accounts`, then `proof`.
fn call<'a, C: Callee, const N: usize, const D: usize>(
    program: &'a C,
    accounts: [CpiAccount<'a>; FIXED_ACCOUNTS],
    proof: &'a [Option<UncheckedAccount>],
    data: [u8; D],
) -> Result<()> {
    let mut all = accounts
        .into_iter()
        .chain(proof.iter().flatten().map(CpiAccount::readonly));
    // `invoke_with_proof` picks `N` as the number of accounts `all` yields.
    let accounts: [CpiAccount<'a>; N] =
        core::array::from_fn(|_| all.next().expect("N is the number of accounts"));
    Cpi::new(program, accounts, data).invoke()
}
