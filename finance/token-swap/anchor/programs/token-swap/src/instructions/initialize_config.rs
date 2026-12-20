use anchor_lang::prelude::*;

use crate::{
    constants::{BASIS_POINTS_DIVISOR, CONFIG_SEED},
    errors::*,
    state::Config,
};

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

pub fn handle_initialize_config(
    context: &mut Context<InitializeConfigAccountConstraints>,
    fee: u16,
    admin_share_bps: u16,
) -> Result<()> {
    // The config can only be created once. It names the admin, who collects
    // a share of every trading fee, and fixes the fee for every pool. Only
    // the wallet that can upgrade the program may create it: that wallet
    // already controls the program's code, so this trusts nobody new.
    // Without this check the first wallet to call would choose the admin and
    // the fees.
    let program_data = context.accounts.program_data.account();
    require!(
        program_data.owned_by(&UPGRADEABLE_LOADER_ID),
        AmmError::NotUpgradeAuthority
    );
    let data = program_data.try_borrow()?;
    require!(
        data.len() >= UPGRADE_AUTHORITY_END
            && data[..PROGRAM_DATA_TAG.len()] == PROGRAM_DATA_TAG
            && data[HAS_UPGRADE_AUTHORITY_OFFSET] == 1
            && data[UPGRADE_AUTHORITY_OFFSET..UPGRADE_AUTHORITY_END]
                == *context.accounts.payer.address().as_ref(),
        AmmError::NotUpgradeAuthority
    );
    drop(data);

    let bump = context.bumps.config;
    let config = &mut context.accounts.config;
    config.admin = *context.accounts.admin.address();
    config.fee = fee;
    config.admin_share_bps = admin_share_bps;
    config.bump = bump;

    Ok(())
}

// The leading underscores are for rustc: `#[derive(Accounts)]` expands these
// into a path that never reads them, so the plain names warn as unused. The
// `constraint` expressions below are the real use.
#[derive(Accounts)]
#[instruction(_fee: u16, _admin_share_bps: u16)]
pub struct InitializeConfigAccountConstraints {
    #[account(
        init,
        payer = payer,
        space = Config::DISCRIMINATOR.len() + Config::INIT_SPACE,
        seeds = [CONFIG_SEED],
        bump,
        constraint = (_fee as u64) < BASIS_POINTS_DIVISOR @ AmmError::InvalidFee,
        constraint = (_admin_share_bps as u64) < BASIS_POINTS_DIVISOR @ AmmError::AdminShareTooHigh,
    )]
    pub config: BorshAccount<Config>,

    /// The admin of the AMM
    /// CHECK: Read only. The upgrade authority names the admin.
    pub admin: UncheckedAccount,

    /// Pays the rent and must be the program's upgrade authority
    #[account(mut)]
    pub payer: Signer,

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

    /// Solana ecosystem accounts
    pub system_program: Program<System>,
}
