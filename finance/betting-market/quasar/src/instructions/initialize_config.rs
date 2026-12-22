use quasar_lang::{pda::Seeds, prelude::*};
use quasar_spl::prelude::*;

use crate::errors::BettingError;
use crate::state::Config;

pub const MAX_FEE_BPS: u16 = 10_000;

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

// The mint is an `InterfaceAccount`, not an `Account`: Quasar 0.2.0's IDL
// build cannot describe the classic layout's `COption` fields, so
// `Account<Mint>` fails `quasar build`. `Program<Token>` still limits every
// call to classic SPL Token, which refuses Token-2022 accounts.
#[derive(Accounts)]
pub struct InitializeConfigAccountConstraints {
    /// Becomes the admin and pays the rent. Must be the program's upgrade
    /// authority.
    #[account(mut)]
    pub admin: Signer,

    pub token_mint: InterfaceAccount<Mint>,

    #[account(init(payer = admin), seeds())]
    pub config: Pda<Account<Config>>,

    /// This program's `ProgramData` account, which the loader keeps at the
    /// address derived from the program's address. It stores the program's
    /// upgrade authority.
    pub program_data: UncheckedAccount,

    pub rent: Sysvar<Rent>,
    pub token_program: Program<Token>,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
pub fn handle_initialize_config(
    accounts: &mut InitializeConfigAccountConstraints,
    default_fee_bps: u16,
    fee_recipient: Address,
) -> Result<()> {
    // The config can only be created once. It names the admin, who alone
    // creates, settles and cancels events, and it fixes the stake token and
    // the fee recipient. Only the wallet that can upgrade the program may
    // create it: that wallet already controls the program's code, so this
    // trusts nobody new. Without this check the first wallet to call would
    // become the admin.
    let (program_data_pda, _) =
        Seeds::new([crate::ID.as_ref()]).canonical(&UPGRADEABLE_LOADER_ID)?;
    if accounts.program_data.address() != &program_data_pda {
        return Err(ProgramError::InvalidSeeds);
    }
    if accounts.program_data.owner() != &UPGRADEABLE_LOADER_ID {
        return Err(ProgramError::IllegalOwner);
    }
    let program_data = accounts.program_data.data();
    let admin_address = accounts.admin.address();
    if program_data.len() < UPGRADE_AUTHORITY_END
        || program_data[..PROGRAM_DATA_TAG.len()] != PROGRAM_DATA_TAG
        || program_data[HAS_UPGRADE_AUTHORITY_OFFSET] != 1
        || &program_data[UPGRADE_AUTHORITY_OFFSET..UPGRADE_AUTHORITY_END] != admin_address.as_ref()
    {
        return Err(BettingError::NotUpgradeAuthority.into());
    }

    require!(default_fee_bps <= MAX_FEE_BPS, BettingError::FeeTooHigh);

    let config = Config {
        admin: *accounts.admin.address(),
        token_mint: *accounts.token_mint.address(),
        fee_recipient,
        default_fee_bps,
        event_count: 0,
        bump: accounts.config.bump(),
    };
    accounts.config.set_inner(&config)
}
