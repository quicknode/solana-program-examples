use quasar_lang::prelude::*;
use quasar_spl::prelude::*;

use crate::{
    errors::RouterError,
    state::{RouterConfig, RouterConfigInner},
};

/// The loader that owns every upgradeable program and its `ProgramData`
/// account.
const UPGRADEABLE_LOADER_ID: Address = address!("BPFLoaderUpgradeab1e11111111111111111111111");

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

    pub usdc_mint: Account<Mint>,

    #[account(init, payer = authority, address = RouterConfig::seeds())]
    pub router_config: Account<RouterConfig>,

    /// This program's `ProgramData` account, which the loader keeps at the
    /// address derived from the program's address. It stores the program's
    /// upgrade authority.
    pub program_data: UncheckedAccount,

    pub rent: Sysvar<Rent>,
    pub token_program: Program<TokenProgram>,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
pub fn handle_initialize_router(
    accounts: &mut InitializeRouterAccountConstraints,
    bumps: &InitializeRouterAccountConstraintsBumps,
) -> Result<(), ProgramError> {
    // The router config can only be created once. It names the authority, who
    // sets the rate every swap trades at. Only the wallet that can upgrade
    // the program may create it: that wallet already controls the program's
    // code, so this trusts nobody new. Without this check the first wallet to
    // call would become the authority and set every rate.
    let (program_data_pda, _) =
        quasar_lang::pda::try_find_program_address(&[crate::ID.as_ref()], &UPGRADEABLE_LOADER_ID)?;
    let program_data_view = accounts.program_data.to_account_view();
    if program_data_view.address() != &program_data_pda {
        return Err(ProgramError::InvalidSeeds);
    }
    if !program_data_view.owned_by(&UPGRADEABLE_LOADER_ID) {
        return Err(ProgramError::IllegalOwner);
    }
    let program_data = program_data_view.try_borrow()?;
    let authority_address = accounts.authority.to_account_view().address();
    if program_data.len() < UPGRADE_AUTHORITY_END
        || program_data[..PROGRAM_DATA_TAG.len()] != PROGRAM_DATA_TAG
        || program_data[HAS_UPGRADE_AUTHORITY_OFFSET] != 1
        || &program_data[UPGRADE_AUTHORITY_OFFSET..UPGRADE_AUTHORITY_END]
            != authority_address.as_ref()
    {
        return Err(RouterError::NotUpgradeAuthority.into());
    }
    drop(program_data);

    accounts.router_config.set_inner(RouterConfigInner {
        authority: *accounts.authority.address(),
        usdc_mint: *accounts.usdc_mint.address(),
        bump: bumps.router_config,
    });
    Ok(())
}
