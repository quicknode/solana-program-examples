use anchor_lang::prelude::*;
use anchor_spl::mint;
use anchor_spl::token_interface::{Mint, TokenInterface};

use crate::{error::BettingError, transfer_fee::require_no_transfer_fee, Config};

pub const MAX_FEE_BPS: u16 = 10_000;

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
pub struct InitializeConfigAccountConstraints {
    /// Becomes the admin and pays the rent. Must be the program's upgrade
    /// authority.
    #[account(mut)]
    pub admin: Signer,

    #[account(mint::token_program = token_program)]
    pub token_mint: InterfaceAccount<Mint>,

    #[account(
        init,
        payer = admin,
        space = Config::DISCRIMINATOR.len() + Config::INIT_SPACE,
        seeds = [b"config"],
        bump
    )]
    pub config: BorshAccount<Config>,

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

    pub token_program: Interface<TokenInterface>,
    pub system_program: Program<System>,
}

pub fn handle_initialize_config(
    context: &mut Context<InitializeConfigAccountConstraints>,
    default_fee_bps: u16,
    fee_recipient: Address,
) -> Result<()> {
    // The config can only be created once. It names the admin, who alone
    // creates, settles and cancels events, and it fixes the stake token and
    // the fee recipient. Only the wallet that can upgrade the program may
    // create it: that wallet already controls the program's code, so this
    // trusts nobody new. Without this check the first wallet to call would
    // become the admin.
    let program_data = context.accounts.program_data.account();
    require!(
        program_data.owned_by(&UPGRADEABLE_LOADER_ID),
        BettingError::NotUpgradeAuthority
    );
    let data = program_data.try_borrow()?;
    require!(
        data.len() >= UPGRADE_AUTHORITY_END
            && data[..PROGRAM_DATA_TAG.len()] == PROGRAM_DATA_TAG
            && data[HAS_UPGRADE_AUTHORITY_OFFSET] == 1
            && data[UPGRADE_AUTHORITY_OFFSET..UPGRADE_AUTHORITY_END]
                == *context.accounts.admin.address().as_ref(),
        BettingError::NotUpgradeAuthority
    );
    drop(data);

    // Every event records the amounts staked into its vault, so a token that
    // keeps a fee from every transfer cannot be the stake token.
    require_no_transfer_fee(context.accounts.token_mint.account())?;

    require!(default_fee_bps <= MAX_FEE_BPS, BettingError::FeeTooHigh);

    *context.accounts.config = Config {
        admin: *context.accounts.admin.address(),
        token_mint: *context.accounts.token_mint.address(),
        fee_recipient,
        default_fee_bps,
        event_count: 0,
        bump: context.bumps.config,
    };
    Ok(())
}
