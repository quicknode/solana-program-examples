use quasar_lang::{pda::Seeds, prelude::*};
use quasar_spl::prelude::*;

use crate::{errors::RouterError, state::RouterConfig};

/// The loader that owns every upgradeable program and its `ProgramData`
/// account.
const UPGRADEABLE_LOADER_ID: Address =
    Address::from_str_const("BPFLoaderUpgradeab1e11111111111111111111111");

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

    // Mints are `InterfaceAccount`s: Quasar 0.2.0's IDL build cannot describe
    // the classic layout's `COption` fields. `Program<Token>` still limits
    // every call to classic SPL Token.
    pub usdc_mint: InterfaceAccount<Mint>,

    #[account(init(payer = authority), seeds())]
    pub router_config: Pda<Account<RouterConfig>>,

    /// This program's `ProgramData` account, which the loader keeps at the
    /// address derived from the program's address. It stores the program's
    /// upgrade authority.
    pub program_data: UncheckedAccount,

    pub rent: Sysvar<Rent>,
    pub token_program: Program<Token>,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
pub fn handle_initialize_router(accounts: &mut InitializeRouterAccountConstraints) -> Result<()> {
    // The router config can only be created once. It names the authority, who
    // sets the rate every swap trades at. Only the wallet that can upgrade
    // the program may create it: that wallet already controls the program's
    // code, so this trusts nobody new. Without this check the first wallet to
    // call would become the authority and set every rate.
    let (program_data_pda, _) =
        Seeds::new([crate::ID.as_ref()]).canonical(&UPGRADEABLE_LOADER_ID)?;
    if accounts.program_data.address() != &program_data_pda {
        return Err(ProgramError::InvalidSeeds);
    }
    if accounts.program_data.owner() != &UPGRADEABLE_LOADER_ID {
        return Err(ProgramError::IllegalOwner);
    }
    let program_data = accounts.program_data.data();
    let authority_address = accounts.authority.address();
    if program_data.len() < UPGRADE_AUTHORITY_END
        || program_data[..PROGRAM_DATA_TAG.len()] != PROGRAM_DATA_TAG
        || program_data[HAS_UPGRADE_AUTHORITY_OFFSET] != 1
        || &program_data[UPGRADE_AUTHORITY_OFFSET..UPGRADE_AUTHORITY_END]
            != authority_address.as_ref()
    {
        return Err(RouterError::NotUpgradeAuthority.into());
    }

    let bump = accounts.router_config.bump();
    accounts.router_config.set_inner(&RouterConfig {
        authority: *accounts.authority.address(),
        usdc_mint: *accounts.usdc_mint.address(),
        bump,
    })
}
