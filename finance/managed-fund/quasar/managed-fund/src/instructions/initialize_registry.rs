use quasar_lang::prelude::*;

use crate::state::Registry;

#[derive(Accounts)]
pub struct InitializeRegistryAccountConstraints {
    #[account(mut)]
    pub authority: Signer,

    #[account(init(payer = authority), seeds(authority))]
    pub registry: Pda<Account<Registry>>,

    pub rent: Sysvar<Rent>,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
pub fn handle_initialize_registry(
    accounts: &mut InitializeRegistryAccountConstraints,
) -> Result<()> {
    let bump = accounts.registry.bump();
    accounts.registry.set_inner(&Registry {
        authority: *accounts.authority.address(),
        bump,
    })
}
