#![no_std]

use quasar_lang::{prelude::*, zeropod::ArrayString};

pub mod instructions;
pub use instructions::CreateSystemAccountAccountConstraints;

declare_id!("ED6f4gweAE7hWPQPXMt4kWxzDJne8VQEm9zkb1tMpFNB");

/// The address data the new account is sized for, as the Anchor version's
/// `AddressData`. Instruction data has one size in Quasar 0.2, so each string
/// is a `u32` length followed by all 50 bytes of room.
#[derive(InstructionData)]
pub struct AddressData {
    pub name: ArrayString<50>,
    pub address: ArrayString<50>,
}

#[program]
mod quasar_rent {
    use super::*;

    /// Create a system account with enough lamports for rent exemption,
    /// sized to hold the given address data (name + address strings).
    #[instruction(0)]
    pub fn create_system_account(
        mut ctx: Ctx<CreateSystemAccountAccountConstraints, AddressData>,
    ) -> Result<()> {
        let AddressData { name, address } = ctx.data;
        instructions::handle_create_system_account(&mut ctx.accounts, &name, &address)
    }
}
