use anchor_lang::prelude::*;
use anchor_spl::token;
use anchor_spl::token_interface::{Mint, TokenAccount, TokenInterface};

use crate::constants::{
    BASIS_POINTS_DENOMINATOR, MARKET_SEED, QUOTE_VAULT_SEED, UNDERLYING_VAULT_SEED,
};
use crate::errors::OptionsError;
use crate::state::Market;
use crate::transfer_fee::require_no_transfer_fee;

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

pub fn handle_initialize_market(
    context: &mut Context<InitializeMarketAccountConstraints>,
    fee_bps: u16,
) -> Result<()> {
    // There is one market per pair of tokens, and it can only be created
    // once. It names the admin, who collects the fees, and fixes the fee
    // taken from every premium. Only the wallet that can upgrade the program
    // may create it: that wallet already controls the program's code, so
    // this trusts nobody new. Without this check the first wallet to call
    // would choose the admin and the fee for the pair.
    let program_data = context.accounts.program_data.account();
    require!(
        program_data.owned_by(&UPGRADEABLE_LOADER_ID),
        OptionsError::NotUpgradeAuthority
    );
    let data = program_data.try_borrow()?;
    require!(
        data.len() >= UPGRADE_AUTHORITY_END
            && data[..PROGRAM_DATA_TAG.len()] == PROGRAM_DATA_TAG
            && data[HAS_UPGRADE_AUTHORITY_OFFSET] == 1
            && data[UPGRADE_AUTHORITY_OFFSET..UPGRADE_AUTHORITY_END]
                == *context.accounts.admin.address().as_ref(),
        OptionsError::NotUpgradeAuthority
    );
    drop(data);

    // The market records the amounts sent to its vaults, so a token that
    // keeps a fee from every transfer cannot be either of its two tokens.
    require_no_transfer_fee(context.accounts.underlying_mint.account())?;
    require_no_transfer_fee(context.accounts.quote_mint.account())?;

    // Options on a token settled in the same token are meaningless.
    require_keys_neq!(
        context.accounts.underlying_mint.address(),
        context.accounts.quote_mint.address(),
        OptionsError::InvalidParameter
    );
    // A fee of 100% or more would leave the writer nothing from a sale. Zero
    // is allowed: a venue run at cost is a valid choice.
    require!(
        fee_bps < BASIS_POINTS_DENOMINATOR as u16,
        OptionsError::InvalidParameter
    );

    let market = &mut context.accounts.market;
    market.admin = *context.accounts.admin.address();
    market.underlying_mint = *context.accounts.underlying_mint.address();
    market.quote_mint = *context.accounts.quote_mint.address();
    market.underlying_vault = *context.accounts.underlying_vault.address();
    market.quote_vault = *context.accounts.quote_vault.address();
    market.underlying_owed = 0;
    market.quote_owed = 0;
    market.fees_owed = 0;
    market.fee_bps = fee_bps;
    market.bump = context.bumps.market;

    Ok(())
}

#[derive(Accounts)]
pub struct InitializeMarketAccountConstraints {
    /// Pays the rent, becomes the market's admin and must be the program's
    /// upgrade authority.
    #[account(mut)]
    pub admin: Signer,

    // One venue per pair, so every option on NVDAx settled in USDC shares the
    // two vaults and the one fee schedule.
    #[account(
        init,
        payer = admin,
        space = Market::DISCRIMINATOR.len() + Market::INIT_SPACE,
        seeds = [MARKET_SEED, underlying_mint.address().as_ref(), quote_mint.address().as_ref()],
        bump,
    )]
    pub market: BorshAccount<Market>,

    pub underlying_mint: InterfaceAccount<Mint>,

    pub quote_mint: InterfaceAccount<Mint>,

    // The market account is the token authority of both vaults: it signs
    // every transfer out of them with its own PDA seeds.
    #[account(
        init,
        payer = admin,
        seeds = [UNDERLYING_VAULT_SEED, market.address().as_ref()],
        bump,
        token::mint = underlying_mint,
        token::authority = market,
        token::token_program = token_program,
    )]
    pub underlying_vault: InterfaceAccount<TokenAccount>,

    #[account(
        init,
        payer = admin,
        seeds = [QUOTE_VAULT_SEED, market.address().as_ref()],
        bump,
        token::mint = quote_mint,
        token::authority = market,
        token::token_program = token_program,
    )]
    pub quote_vault: InterfaceAccount<TokenAccount>,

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
