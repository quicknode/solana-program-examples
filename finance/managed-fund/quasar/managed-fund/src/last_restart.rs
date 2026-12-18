//! The LastRestartSlot sysvar: the slot of the most recent cluster restart,
//! or 0 if the cluster has never restarted (SIMD-0047). quasar-lang ships
//! only the Clock and Rent sysvars, so this program declares the 8-byte
//! layout itself; `SysvarData::get` reads it through the same
//! `sol_get_sysvar` syscall quasar's own sysvars use.
//!
//! Why the program reads it: the fund checks Pyth freshness in seconds, and
//! under Alpenglow each leader sets the Clock's `unix_timestamp`, which may
//! advance by at most twice the slot time elapsed since the parent block. A
//! halt barely advances the slot count, so after a restart the timestamp
//! cannot jump forward by the length of the halt: it trails real time and
//! catches up gradually. A price published just before the halt can therefore
//! still look fresh by seconds. `oracle::load_price` rejects any price posted
//! at or before the restart slot, so deposits and rebalances pause until Pyth
//! posts again.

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
