use {crate::state::Counter, quasar_lang::prelude::*};

/// Accounts for creating a new counter.
/// The counter is derived as a PDA from ["counter", payer] seeds.
#[derive(Accounts)]
pub struct InitializeCounterAccountConstraints {
    #[account(mut)]
    pub payer: Signer,
    #[account(init(payer = payer), seeds(payer))]
    pub counter: Pda<Account<Counter>>,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
pub fn handle_initialize_counter(accounts: &mut InitializeCounterAccountConstraints) -> Result<()> {
    accounts.counter.set_inner(&Counter { count: 0 })
}
