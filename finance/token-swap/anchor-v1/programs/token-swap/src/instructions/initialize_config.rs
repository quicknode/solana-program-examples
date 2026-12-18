use anchor_lang::prelude::*;
use anchor_lang::solana_program::bpf_loader_upgradeable;

use crate::{
    constants::{BASIS_POINTS_DIVISOR, CONFIG_SEED},
    errors::*,
    state::Config,
};

pub fn handle_initialize_config(
    context: Context<InitializeConfigAccountConstraints>,
    fee: u16,
    admin_share_bps: u16,
) -> Result<()> {
    // The config can only be created once. It names the admin, who collects
    // a share of every trading fee, and fixes the fee for every pool. Only
    // the wallet that can upgrade the program may create it: that wallet
    // already controls the program's code, so this trusts nobody new.
    // Without this check the first wallet to call would choose the admin and
    // the fees.
    require!(
        context.accounts.program_data.upgrade_authority_address
            == Some(context.accounts.payer.key()),
        AmmError::NotUpgradeAuthority
    );

    let bump = context.bumps.config;
    let config = &mut context.accounts.config;
    config.admin = context.accounts.admin.key();
    config.fee = fee;
    config.admin_share_bps = admin_share_bps;
    config.bump = bump;

    Ok(())
}

#[derive(Accounts)]
#[instruction(fee: u16, admin_share_bps: u16)]
pub struct InitializeConfigAccountConstraints<'info> {
    #[account(
        init,
        payer = payer,
        space = Config::DISCRIMINATOR.len() + Config::INIT_SPACE,
        seeds = [CONFIG_SEED],
        bump,
        constraint = (fee as u64) < BASIS_POINTS_DIVISOR @ AmmError::InvalidFee,
        constraint = (admin_share_bps as u64) < BASIS_POINTS_DIVISOR @ AmmError::AdminShareTooHigh,
    )]
    pub config: Account<'info, Config>,

    /// The admin of the AMM
    /// CHECK: Read only. The upgrade authority names the admin.
    pub admin: UncheckedAccount<'info>,

    /// Pays the rent and must be the program's upgrade authority
    #[account(mut)]
    pub payer: Signer<'info>,

    /// This program's `ProgramData` account, which the loader keeps at the
    /// address derived from the program's address. It stores the program's
    /// upgrade authority.
    #[account(
        seeds = [crate::ID.as_ref()],
        bump,
        seeds::program = bpf_loader_upgradeable::ID,
    )]
    pub program_data: Account<'info, ProgramData>,

    /// Solana ecosystem accounts
    pub system_program: Program<'info, System>,
}
