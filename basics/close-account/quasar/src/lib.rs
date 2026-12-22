#![no_std]

use quasar_lang::{prelude::*, zeropod::ArrayString};

pub mod instructions;
pub use instructions::{CloseUserAccountConstraints, CreateUserAccountConstraints};
pub mod state;
pub use state::*;

declare_id!("99TQtoDdQ5NS2v5Ppha93aqEmv3vV9VZVfHTP5rGST3c");

/// The `create_user` instruction's data. Instruction data has one size in
/// Quasar 0.2, so the name is a `u32` length followed by all 50 bytes of
/// room.
#[derive(InstructionData)]
pub struct CreateUserArgs {
    pub name: ArrayString<50>,
}

#[program]
mod quasar_close_account {
    use super::*;

    /// Create a user account with a name.
    #[instruction(0)]
    pub fn create_user(mut ctx: Ctx<CreateUserAccountConstraints, CreateUserArgs>) -> Result<()> {
        let name = ctx.data.name;
        instructions::handle_create_user(&mut ctx.accounts, &name)
    }

    /// Close a user account and return lamports to the user.
    #[instruction(1)]
    pub fn close_user(mut ctx: Ctx<CloseUserAccountConstraints>) -> Result<()> {
        instructions::handle_close_user(&mut ctx.accounts)
    }
}
