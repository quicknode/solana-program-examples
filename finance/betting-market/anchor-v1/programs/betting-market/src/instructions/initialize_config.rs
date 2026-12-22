use anchor_lang::prelude::*;
use anchor_lang::solana_program::bpf_loader_upgradeable;
use anchor_spl::token_interface::{Mint, TokenInterface};

use crate::{error::BettingError, transfer_fee::require_no_transfer_fee, Config};

pub const MAX_FEE_BPS: u16 = 10_000;

#[derive(Accounts)]
pub struct InitializeConfigAccountConstraints<'info> {
    /// Becomes the admin and pays the rent. Must be the program's upgrade
    /// authority.
    #[account(mut)]
    pub admin: Signer<'info>,

    #[account(mint::token_program = token_program)]
    pub token_mint: InterfaceAccount<'info, Mint>,

    #[account(
        init,
        payer = admin,
        space = Config::DISCRIMINATOR.len() + Config::INIT_SPACE,
        seeds = [b"config"],
        bump
    )]
    pub config: Account<'info, Config>,

    /// This program's `ProgramData` account, which the loader keeps at the
    /// address derived from the program's address. It stores the program's
    /// upgrade authority.
    #[account(
        seeds = [crate::ID.as_ref()],
        bump,
        seeds::program = bpf_loader_upgradeable::ID,
    )]
    pub program_data: Account<'info, ProgramData>,

    pub token_program: Interface<'info, TokenInterface>,
    pub system_program: Program<'info, System>,
}

pub fn handle_initialize_config(
    context: Context<InitializeConfigAccountConstraints>,
    default_fee_bps: u16,
    fee_recipient: Pubkey,
) -> Result<()> {
    // The config can only be created once. It names the admin, who alone
    // creates, settles and cancels events, and it fixes the stake token and
    // the fee recipient. Only the wallet that can upgrade the program may
    // create it: that wallet already controls the program's code, so this
    // trusts nobody new. Without this check the first wallet to call would
    // become the admin.
    require!(
        context.accounts.program_data.upgrade_authority_address
            == Some(context.accounts.admin.key()),
        BettingError::NotUpgradeAuthority
    );

    // Every event records the amounts staked into its vault, so a token that
    // keeps a fee from every transfer cannot be the stake token.
    require_no_transfer_fee(&context.accounts.token_mint.to_account_info())?;

    require!(default_fee_bps <= MAX_FEE_BPS, BettingError::FeeTooHigh);

    context.accounts.config.set_inner(Config {
        admin: context.accounts.admin.key(),
        token_mint: context.accounts.token_mint.key(),
        fee_recipient,
        default_fee_bps,
        event_count: 0,
        bump: context.bumps.config,
    });
    Ok(())
}
