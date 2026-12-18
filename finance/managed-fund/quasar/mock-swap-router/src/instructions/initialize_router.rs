use quasar_lang::prelude::*;
use quasar_spl::prelude::*;

use crate::state::RouterConfig;

#[derive(Accounts)]
pub struct InitializeRouterAccountConstraints {
    #[account(mut)]
    pub authority: Signer,

    // Mints are `InterfaceAccount`s: Quasar 0.2.0's IDL build cannot describe
    // the classic layout's `COption` fields. `Program<Token>` still limits
    // every call to classic SPL Token.
    pub usdc_mint: InterfaceAccount<Mint>,

    #[account(init(payer = authority), seeds())]
    pub router_config: Pda<Account<RouterConfig>>,

    pub rent: Sysvar<Rent>,
    pub token_program: Program<Token>,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
pub fn handle_initialize_router(accounts: &mut InitializeRouterAccountConstraints) -> Result<()> {
    let bump = accounts.router_config.bump();
    accounts.router_config.set_inner(&RouterConfig {
        authority: *accounts.authority.address(),
        usdc_mint: *accounts.usdc_mint.address(),
        bump,
    })
}
