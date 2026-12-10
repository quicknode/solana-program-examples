// v2's `#[derive(Accounts)]` binds the `#[instruction(...)]` args in more
// than one generated item, and only the one evaluating the constraints below
// reads them, so the binding looks unused to rustc even though `space` uses it.
#![allow(unused_variables)]

use anchor_lang::prelude::*;
use anchor_spl::mint;
use anchor_spl::{
    associated_token::AssociatedToken,
    token_interface::{Mint, TokenAccount, TokenInterface},
};

use crate::error::FundError;
use crate::state::{Fund, Registry, MAX_ASSETS};

/// Highest annual management fee a manager may set, in basis points (10%).
/// `collect_fees` mints shares to the manager and dilutes every depositor,
/// so an uncapped fee would let a manager drain the fund by configuration;
/// 10% per year is already far above typical fund management fees.
pub const MAX_FEE_BPS: u16 = 1_000;

/// Highest slippage tolerance a manager may set, in basis points (10%).
/// deposit/rebalance reject a swap whose output deviates from the Pyth price by
/// more than this; capping it stops a manager from setting a tolerance so loose
/// that the bound is meaningless.
pub const MAX_SLIPPAGE_BPS: u16 = 1_000;

/// Lowest rebalance threshold a manager may set, in basis points of the fund's
/// value (one percentage point). Every rebalance pays slippage, so a threshold
/// near zero would let anyone trade the fund on every small price move.
pub const MIN_REBALANCE_THRESHOLD_BPS: u16 = 100;

/// Highest rebalance threshold a manager may set (twenty percentage points).
/// Past that, the target weights stop describing what the fund holds.
pub const MAX_REBALANCE_THRESHOLD_BPS: u16 = 2_000;

#[derive(Accounts)]
#[instruction(index: u64)]
pub struct InitializeFundAccountConstraints {
    #[account(mut)]
    pub manager: Signer,

    pub usdc_mint: InterfaceAccount<Mint>,

    /// Registry whose approved assets this fund may hold.
    pub registry: BorshAccount<Registry>,

    #[account(
        init,
        payer = manager,
        space = Fund::DISCRIMINATOR.len() + Fund::INIT_SPACE,
        seeds = [b"fund", index.to_le_bytes()],
        bump
    )]
    pub fund: BorshAccount<Fund>,

    #[account(
        init,
        payer = manager,
        mint::decimals = 6,
        mint::authority = fund,
        mint::freeze_authority = fund,
        mint::token_program = token_program,
        seeds = [b"share_mint", fund.address().as_ref()],
        bump
    )]
    pub share_mint: InterfaceAccount<Mint>,

    /// Vault's USDC token account - fund PDA is the authority
    // `init_if_needed`, not `init`: this vault's address is the fund PDA's
    // associated token account, and the fund PDA comes only from `index`, so
    // anyone can create the vault before the fund is opened. With `init`, that
    // would stop the fund at this index from ever being opened, since this
    // program never closes the vault. Tokens already in it sit outside
    // `usdc_holdings`, like any other donation.
    #[account(
        init_if_needed,
        payer = manager,
        associated_token::mint = usdc_mint,
        associated_token::authority = fund,
        associated_token::token_program = token_program
    )]
    pub vault_usdc: InterfaceAccount<TokenAccount>,

    pub associated_token_program: Program<AssociatedToken>,
    pub token_program: Interface<TokenInterface>,
    pub system_program: Program<System>,
}

pub fn handle_initialize_fund(
    context: &mut Context<InitializeFundAccountConstraints>,
    index: u64,
    fee_bps: u16,
    max_slippage_bps: u16,
    rebalance_threshold_bps: u16,
    swap_router: Address,
) -> Result<()> {
    require!(fee_bps <= MAX_FEE_BPS, FundError::FeeTooHigh);
    require!(
        max_slippage_bps <= MAX_SLIPPAGE_BPS,
        FundError::SlippageConfigTooHigh
    );
    require!(
        (MIN_REBALANCE_THRESHOLD_BPS..=MAX_REBALANCE_THRESHOLD_BPS)
            .contains(&rebalance_threshold_bps),
        FundError::RebalanceThresholdOutOfRange
    );

    let clock = Clock::get()?;

    *context.accounts.fund = Fund {
        index,
        manager: *context.accounts.manager.address(),
        registry: *context.accounts.registry.address(),
        share_mint: *context.accounts.share_mint.address(),
        usdc_mint: *context.accounts.usdc_mint.address(),
        usdc_decimals: context.accounts.usdc_mint.decimals(),
        swap_router,
        fee_bps,
        max_slippage_bps,
        rebalance_threshold_bps,
        total_shares: 0,
        usdc_holdings: 0,
        asset_holdings: [0; MAX_ASSETS as usize],
        last_fee_accrual_timestamp: clock.unix_timestamp,
        asset_count: 0,
        total_weight_bps: 0,
        bump: context.bumps.fund,
    };

    Ok(())
}
