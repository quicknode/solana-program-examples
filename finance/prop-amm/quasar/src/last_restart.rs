//! The LastRestartSlot sysvar: the slot of the most recent cluster restart,
//! or 0 if the cluster has never restarted (SIMD-0047). quasar-lang ships
//! only the Clock and Rent sysvars, so this program declares the 8-byte
//! layout itself; `SysvarData::get` reads it through the same
//! `sol_get_sysvar` syscall quasar's own sysvars use.
//!
//! Why the program reads it: a halt stops the slot count but not the wall
//! clock, so after a restart an oracle price can look fresh in slots while
//! its value is hours old. `shared::read_oracle_price` rejects any price
//! stamped at or before the restart slot, so the market refuses to quote
//! until the publisher posts again.

use quasar_lang::{
    prelude::{Address, SysvarData},
    zeropod::ZeroPod,
};

/// The sysvar's whole data: one little-endian u64.
#[derive(ZeroPod, Clone, Copy)]
#[zeropod(crate = quasar_lang::zeropod)]
pub struct LastRestartSlot {
    pub last_restart_slot: u64,
}

impl SysvarData for LastRestartSlot {
    const ID: Address = Address::from_str_const("SysvarLastRestartS1ot1111111111111111111111");
}
