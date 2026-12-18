#![no_std]

use quasar_lang::{prelude::*, zeropod::ArrayString};

pub mod instructions;
pub use instructions::CreateAddressInfoAccountConstraints;
pub mod state;
pub use state::*;

declare_id!("GpVcgWdgVErgLqsn8VYUch6EqDerMgNqoLSmGyKrd6MR");

/// The `create_address_info` instruction's data. Instruction data has one
/// size in Quasar 0.2, so each string is a `u32` length followed by all 50
/// bytes of room.
#[derive(InstructionData)]
pub struct CreateAddressInfoArgs {
    pub house_number: u8,
    pub name: ArrayString<50>,
    pub street: ArrayString<50>,
    pub city: ArrayString<50>,
}

#[program]
mod quasar_account_data {
    use super::*;

    /// Create an address info account with name, house number, street, and city.
    #[instruction(0)]
    pub fn create_address_info(
        mut ctx: Ctx<CreateAddressInfoAccountConstraints, CreateAddressInfoArgs>,
    ) -> Result<()> {
        let CreateAddressInfoArgs {
            house_number,
            name,
            street,
            city,
        } = ctx.data;
        instructions::handle_create_address_info(
            &mut ctx.accounts,
            &name,
            house_number,
            &street,
            &city,
        )
    }
}
