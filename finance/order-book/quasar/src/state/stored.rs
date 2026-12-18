use quasar_lang::{account::Kind, error::Error, prelude::*, zeropod};

/// Copies out the whole `K` an account holds, after checking that this
/// program owns it and that it starts with `K`'s discriminator. A handler
/// edits the copy and writes it back with `set_inner` (a declared account)
/// or `write_stored` (a remaining account).
///
/// Remaining accounts arrive as `UncheckedAccount`s because `place_order`
/// takes Order and MarketUser accounts in one list, and Quasar 0.2.0's
/// `Remaining<W>` checks every account as the same wrapper `W`. This read
/// makes the checks `Account<K>` would make: owner, discriminator, and a
/// valid `K` that fills the data exactly.
pub fn read_stored<K: Kind>(account: &impl Wrapper) -> Result<K> {
    if *account.owner() != K::OWNER {
        return Err(ProgramError::IllegalOwner);
    }
    let body = account
        .data()
        .strip_prefix(K::DISCRIMINATOR)
        .ok_or(Error::Discriminator)?;
    zeropod::from_slice(body).map_err(|_| ProgramError::InvalidAccountData)
}

/// Writes `value` back over the account `read_stored` read it from. The
/// runtime accepts the write because `read_stored` checked that this program
/// owns the account; the length never changes, because every kind this
/// program stores has a fixed size.
pub fn write_stored<K: Kind>(account: &mut UncheckedAccount, value: &K) -> Result<()> {
    let start = K::DISCRIMINATOR.len();
    zeropod::write(value, &mut account.data_mut()[start..])?;
    Ok(())
}
