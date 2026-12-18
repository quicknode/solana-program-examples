//! The swap router program, as a callee whose address the fund stores.
//!
//! Quasar 0.2.0 calls a program through a `Callee`: `Program<P>` and
//! `Interface<I>` name the program by a compile-time ID. The fund instead
//! stores its router's address in `Fund::swap_router`, chosen when the fund is
//! created, so the handlers check the passed account against that address and
//! call it through this wrapper, whose address is the account's own key.

use quasar_lang::{
    input::{Checked, Entry, Privileges},
    prelude::*,
    wrapper::{Callee, ProgramIds},
};

/// The account passed as the swap router program. Loading it checks nothing,
/// as the `UncheckedAccount` it replaces did: each handler compares its key
/// with `Fund::swap_router` before the first call.
pub struct RouterProgram(Entry);

impl Wrapper for RouterProgram {
    const REQUIRES: Privileges = Privileges::NONE;

    fn from_entry(entry: Entry, _: Checked) -> Result<Self> {
        Ok(Self(entry))
    }

    fn entry(&self) -> &Entry {
        &self.0
    }

    fn entry_mut(&mut self) -> &mut Entry {
        &mut self.0
    }

    fn into_entry(self) -> Entry {
        self.0
    }
}

/// The programs a call to `RouterProgram` may go to, which are not known when
/// compiling. Quasar reads this list only to decide whether a call can change
/// a wrapper whose length varies; the router calls pass only fixed-length
/// token accounts and `UncheckedAccount`s, and every writable token account
/// is reloaded after each call.
pub struct AnyRouter;

impl ProgramIds for AnyRouter {
    const IDS: &'static [Address] = &[];
}

impl Callee for RouterProgram {
    type Ids = AnyRouter;
}

/// The router's instruction data: its one-byte discriminator, then two
/// little-endian `u64`s (the amount in and the minimum out).
pub fn swap_data(discriminator: u8, amount_in: u64, minimum_out: u64) -> [u8; 17] {
    let mut data = [0u8; 17];
    data[0] = discriminator;
    data[1..9].copy_from_slice(&amount_in.to_le_bytes());
    data[9..17].copy_from_slice(&minimum_out.to_le_bytes());
    data
}
