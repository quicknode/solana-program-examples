use anchor_lang::prelude::*;
use anchor_spl::token_interface::{Mint, TokenInterface};

use crate::{error::RouterError, state::RouterConfig};

/// The loader that owns every upgradeable program and its `ProgramData`
/// account.
pub const UPGRADEABLE_LOADER_ID: Address =
    anchor_lang::address!("BPFLoaderUpgradeab1e11111111111111111111111");

/// Layout of a `ProgramData` account: a 4-byte tag, the 8-byte slot of the
/// last deploy, a 1-byte flag saying whether there is an upgrade authority,
/// then the authority's 32-byte address.
const PROGRAM_DATA_TAG: [u8; 4] = [3, 0, 0, 0];
const HAS_UPGRADE_AUTHORITY_OFFSET: usize = 12;
const UPGRADE_AUTHORITY_OFFSET: usize = 13;
const UPGRADE_AUTHORITY_END: usize = UPGRADE_AUTHORITY_OFFSET + 32;

#[derive(Accounts)]
pub struct InitializeRouterAccountConstraints {
    /// Pays the rent, is recorded as the router's authority, and must be the
    /// program's upgrade authority.
    #[account(mut)]
    pub authority: Signer,

    pub usdc_mint: InterfaceAccount<Mint>,

    #[account(
        init,
        payer = authority,
        space = RouterConfig::DISCRIMINATOR.len() + RouterConfig::INIT_SPACE,
        seeds = [b"router_config"],
        bump
    )]
    pub router_config: BorshAccount<RouterConfig>,

    /// This program's `ProgramData` account, which the loader keeps at the
    /// address derived from the program's address. It stores the program's
    /// upgrade authority.
    /// CHECK: the seeds pin the address; the handler checks the owner and
    /// reads the upgrade authority.
    #[account(
        seeds = [crate::ID.as_ref()],
        bump,
        seeds::program = UPGRADEABLE_LOADER_ID,
    )]
    pub program_data: UncheckedAccount,

    pub token_program: Interface<TokenInterface>,
    pub system_program: Program<System>,
}

pub fn handle_initialize_router(
    context: &mut Context<InitializeRouterAccountConstraints>,
    _usdc_mint: Address,
) -> Result<()> {
    // The router config can only be created once. It names the authority, who
    // sets the rate every swap trades at. Only the wallet that can upgrade
    // the program may create it: that wallet already controls the program's
    // code, so this trusts nobody new. Without this check the first wallet to
    // call would become the authority and set every rate.
    let program_data = context.accounts.program_data.account();
    require!(
        program_data.owned_by(&UPGRADEABLE_LOADER_ID),
        RouterError::NotUpgradeAuthority
    );
    let data = program_data.try_borrow()?;
    require!(
        data.len() >= UPGRADE_AUTHORITY_END
            && data[..PROGRAM_DATA_TAG.len()] == PROGRAM_DATA_TAG
            && data[HAS_UPGRADE_AUTHORITY_OFFSET] == 1
            && data[UPGRADE_AUTHORITY_OFFSET..UPGRADE_AUTHORITY_END]
                == *context.accounts.authority.address().as_ref(),
        RouterError::NotUpgradeAuthority
    );
    drop(data);

    *context.accounts.router_config = RouterConfig {
        authority: *context.accounts.authority.address(),
        usdc_mint: *context.accounts.usdc_mint.address(),
        bump: context.bumps.router_config,
    };
    Ok(())
}
