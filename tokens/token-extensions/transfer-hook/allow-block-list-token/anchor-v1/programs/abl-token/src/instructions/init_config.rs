use crate::{ABListError, Config, CONFIG_SEED};
use anchor_lang::{prelude::*, solana_program::bpf_loader_upgradeable};

#[derive(Accounts)]
pub struct InitConfigAccountConstraints<'info> {
    #[account(mut)]
    pub payer: Signer<'info>,

    #[account(
        init,
        payer = payer,
        space = Config::DISCRIMINATOR.len() + Config::INIT_SPACE,
        seeds = [CONFIG_SEED],
        bump,
    )]
    pub config: Box<Account<'info, Config>>,

    /// This program's `ProgramData` account, which the loader keeps at the
    /// address derived from the program's address. It stores the program's
    /// upgrade authority.
    #[account(
        seeds = [crate::ID.as_ref()],
        bump,
        seeds::program = bpf_loader_upgradeable::ID,
    )]
    pub program_data: Account<'info, ProgramData>,

    pub system_program: Program<'info, System>,
}

impl InitConfigAccountConstraints<'_> {
    pub fn init_config(&mut self, config_bump: u8) -> Result<()> {
        // The config names the wallet that controls every allow and block
        // list. Only the wallet that can upgrade the program may create it:
        // that wallet already controls the program's code, so this trusts
        // nobody new. Without this check the first wallet to call would
        // become the authority.
        require!(
            self.program_data.upgrade_authority_address == Some(self.payer.key()),
            ABListError::NotUpgradeAuthority
        );

        self.config.set_inner(Config {
            authority: self.payer.key(),
            bump: config_bump,
        });

        Ok(())
    }
}
