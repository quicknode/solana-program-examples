use {crate::state::PowerStatus, quasar_lang::prelude::*};

/// Accounts for initialising the power status (PDA seeded by "power").
#[derive(Accounts)]
pub struct InitializeLeverAccountConstraints {
    #[account(mut)]
    pub payer: Signer,
    #[account(init(payer = payer), seeds())]
    pub power: Pda<Account<PowerStatus>>,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
pub fn handle_initialize(accounts: &mut InitializeLeverAccountConstraints) -> Result<()> {
    // Power starts off (false).
    accounts.power.set_inner(&PowerStatus { is_on: false })
}
