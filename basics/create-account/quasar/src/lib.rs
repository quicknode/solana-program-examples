#![no_std]

use quasar_lang::prelude::*;

pub mod instructions;
pub use instructions::CreateSystemAccountAccountConstraints;

declare_id!("ARVNCsYKDQsCLHbwUTJLpFXVrJdjhWZStyzvxmKe2xHi");

#[program]
mod quasar_create_account {
    use super::*;

    /// Create a new system-owned account via CPI to the system program.
    #[instruction(0)]
    pub fn create_system_account(
        mut ctx: Ctx<CreateSystemAccountAccountConstraints>,
    ) -> Result<()> {
        instructions::handle_create_system_account(&mut ctx.accounts)
    }
}
