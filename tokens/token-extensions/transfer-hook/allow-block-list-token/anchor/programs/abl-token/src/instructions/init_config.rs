use crate::{ABListError, Config, CONFIG_SEED};
use anchor_lang::prelude::*;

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
pub struct InitConfigAccountConstraints {
    #[account(mut)]
    pub payer: Signer,

    #[account(
        init,
        payer = payer,
        space = Config::DISCRIMINATOR.len() + Config::INIT_SPACE,
        seeds = [CONFIG_SEED],
        bump,
    )]
    pub config: BorshAccount<Config>,

    /// This program's `ProgramData` account, which the loader keeps at the
    /// address derived from the program's address. It stores the program's
    /// upgrade authority.
    /// CHECK: the seeds pin the address; `init_config` checks the owner and
    /// reads the upgrade authority.
    #[account(
        seeds = [crate::ID.as_ref()],
        bump,
        seeds::program = UPGRADEABLE_LOADER_ID,
    )]
    pub program_data: UncheckedAccount,

    pub system_program: Program<System>,
}

impl InitConfigAccountConstraints {
    pub fn init_config(&mut self, config_bump: u8) -> Result<()> {
        // The config names the wallet that controls every allow and block
        // list. Only the wallet that can upgrade the program may create it:
        // that wallet already controls the program's code, so this trusts
        // nobody new. Without this check the first wallet to call would
        // become the authority.
        let program_data = self.program_data.account();
        require!(
            program_data.owned_by(&UPGRADEABLE_LOADER_ID),
            ABListError::NotUpgradeAuthority
        );
        let data = program_data.try_borrow()?;
        require!(
            data.len() >= UPGRADE_AUTHORITY_END
                && data[..PROGRAM_DATA_TAG.len()] == PROGRAM_DATA_TAG
                && data[HAS_UPGRADE_AUTHORITY_OFFSET] == 1
                && data[UPGRADE_AUTHORITY_OFFSET..UPGRADE_AUTHORITY_END]
                    == *self.payer.address().as_ref(),
            ABListError::NotUpgradeAuthority
        );
        drop(data);

        *self.config = Config {
            authority: *self.payer.address(),
            bump: config_bump,
        };

        Ok(())
    }
}
