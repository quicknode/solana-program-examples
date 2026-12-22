use anchor_lang::prelude::*;
use anchor_lang::solana_program::bpf_loader_upgradeable;
use anchor_spl::token_interface::{Mint, TokenInterface};

use crate::{error::RouterError, state::RouterConfig};

#[derive(Accounts)]
pub struct InitializeRouterAccountConstraints<'info> {
    /// Pays the rent, is recorded as the router's authority, and must be the
    /// program's upgrade authority.
    #[account(mut)]
    pub authority: Signer<'info>,

    pub usdc_mint: InterfaceAccount<'info, Mint>,

    #[account(
        init,
        payer = authority,
        space = RouterConfig::DISCRIMINATOR.len() + RouterConfig::INIT_SPACE,
        seeds = [b"router_config"],
        bump
    )]
    pub router_config: Account<'info, RouterConfig>,

    /// This program's `ProgramData` account, which the loader keeps at the
    /// address derived from the program's address. It stores the program's
    /// upgrade authority.
    #[account(
        seeds = [crate::ID.as_ref()],
        bump,
        seeds::program = bpf_loader_upgradeable::ID,
    )]
    pub program_data: Account<'info, ProgramData>,

    pub token_program: Interface<'info, TokenInterface>,
    pub system_program: Program<'info, System>,
}

pub fn handle_initialize_router(
    context: Context<InitializeRouterAccountConstraints>,
    _usdc_mint: Pubkey,
) -> Result<()> {
    // The router config can only be created once. It names the authority, who
    // sets the rate every swap trades at. Only the wallet that can upgrade
    // the program may create it: that wallet already controls the program's
    // code, so this trusts nobody new. Without this check the first wallet to
    // call would become the authority and set every rate.
    require!(
        context.accounts.program_data.upgrade_authority_address
            == Some(context.accounts.authority.key()),
        RouterError::NotUpgradeAuthority
    );

    context.accounts.router_config.set_inner(RouterConfig {
        authority: context.accounts.authority.key(),
        usdc_mint: context.accounts.usdc_mint.key(),
        bump: context.bumps.router_config,
    });
    Ok(())
}
