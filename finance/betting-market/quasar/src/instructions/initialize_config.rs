use quasar_lang::prelude::*;
use quasar_spl::prelude::*;

use crate::errors::BettingError;
use crate::state::{Config, ConfigInner};

pub const MAX_FEE_BPS: u16 = 10_000;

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
pub struct InitializeConfigAccountConstraints {
    /// Becomes the admin and pays the rent. Must be the program's upgrade
    /// authority.
    #[account(mut)]
    pub admin: Signer,

    pub token_mint: Account<Mint>,

    #[account(init, payer = admin, address = Config::seeds())]
    pub config: Account<Config>,

    /// This program's `ProgramData` account, which the loader keeps at the
    /// address derived from the program's address. It stores the program's
    /// upgrade authority.
    pub program_data: UncheckedAccount,

    pub rent: Sysvar<Rent>,
    pub token_program: Program<TokenProgram>,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
pub fn handle_initialize_config(
    accounts: &mut InitializeConfigAccountConstraints,
    default_fee_bps: u16,
    fee_recipient: Address,
    bumps: &InitializeConfigAccountConstraintsBumps,
) -> Result<(), ProgramError> {
    // The config can only be created once. It names the admin, who alone
    // creates, settles and cancels events, and it fixes the stake token and
    // the fee recipient. Only the wallet that can upgrade the program may
    // create it: that wallet already controls the program's code, so this
    // trusts nobody new. Without this check the first wallet to call would
    // become the admin.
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
    let admin_address = accounts.admin.to_account_view().address();
    if program_data.len() < UPGRADE_AUTHORITY_END
        || program_data[..PROGRAM_DATA_TAG.len()] != PROGRAM_DATA_TAG
        || program_data[HAS_UPGRADE_AUTHORITY_OFFSET] != 1
        || &program_data[UPGRADE_AUTHORITY_OFFSET..UPGRADE_AUTHORITY_END] != admin_address.as_ref()
    {
        return Err(BettingError::NotUpgradeAuthority.into());
    }
    drop(program_data);

    require!(default_fee_bps <= MAX_FEE_BPS, BettingError::FeeTooHigh);

    accounts.config.set_inner(ConfigInner {
        admin: *accounts.admin.address(),
        token_mint: *accounts.token_mint.address(),
        fee_recipient,
        default_fee_bps,
        event_count: 0,
        bump: bumps.config,
    });
    Ok(())
}
