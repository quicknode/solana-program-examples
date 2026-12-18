use {
    crate::{BASIS_POINTS_DIVISOR, ConfigPda, error::AmmError, state::Config},
    quasar_lang::{pda::Seeds, prelude::*},
};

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

/// `Config` is a global singleton: one account per deployed program, derived
/// at the fixed seed `b"config"`. There is no `id` parameter - calling this
/// twice for the same program will fail because the account already exists.
#[derive(Accounts)]
pub struct InitializeConfigAccountConstraints {
    #[account(init(payer = payer), seeds())]
    pub config: Pda<Account<Config>, ConfigPda>,
    /// Admin authority for the AMM. The upgrade authority names it.
    pub admin: UncheckedAccount,
    /// Pays the rent and must be the program's upgrade authority.
    #[account(mut)]
    pub payer: Signer,
    /// This program's `ProgramData` account, which the loader keeps at the
    /// address derived from the program's address. It stores the program's
    /// upgrade authority.
    pub program_data: UncheckedAccount,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
pub fn handle_initialize_config(
    accounts: &mut InitializeConfigAccountConstraints,
    fee: u16,
    admin_share_bps: u16,
) -> Result<()> {
    // The config can only be created once. It names the admin, who collects
    // a share of every trading fee, and fixes the fee for every pool. Only
    // the wallet that can upgrade the program may create it: that wallet
    // already controls the program's code, so this trusts nobody new.
    // Without this check the first wallet to call would choose the admin and
    // the fees.
    let (program_data_pda, _) =
        Seeds::new([crate::ID.as_ref()]).canonical(&UPGRADEABLE_LOADER_ID)?;
    if accounts.program_data.address() != &program_data_pda {
        return Err(ProgramError::InvalidSeeds);
    }
    if accounts.program_data.owner() != &UPGRADEABLE_LOADER_ID {
        return Err(ProgramError::IllegalOwner);
    }
    let program_data = accounts.program_data.data();
    let payer_address = accounts.payer.address();
    if program_data.len() < UPGRADE_AUTHORITY_END
        || program_data[..PROGRAM_DATA_TAG.len()] != PROGRAM_DATA_TAG
        || program_data[HAS_UPGRADE_AUTHORITY_OFFSET] != 1
        || &program_data[UPGRADE_AUTHORITY_OFFSET..UPGRADE_AUTHORITY_END] != payer_address.as_ref()
    {
        return Err(AmmError::NotUpgradeAuthority.into());
    }

    require!((fee as u64) < BASIS_POINTS_DIVISOR, AmmError::InvalidFee);
    // `admin_share_bps` is the basis-points slice of the trading fee that
    // goes to the admin (rest goes to LPs). Anything >= 10_000 is nonsensical
    // (admin can't take more than the whole fee).
    require!(
        (admin_share_bps as u64) < BASIS_POINTS_DIVISOR,
        AmmError::AdminShareTooHigh
    );
    accounts.config.set_inner(&Config {
        admin: *accounts.admin.address(),
        fee,
        admin_share_bps,
    })?;
    Ok(())
}
