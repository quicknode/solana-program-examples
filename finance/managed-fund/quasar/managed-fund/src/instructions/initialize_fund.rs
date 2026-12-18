use quasar_lang::{prelude::*, system, sysvar::RentSource, wrapper::ProgramId};
use quasar_spl::prelude::*;

use crate::InitializeFundArgs;
use crate::errors::FundError;
use crate::state::{Fund, Registry, ShareMintPda, UsdcVaultPda};
use crate::token_calls::{MINT_LEN, TOKEN_ACCOUNT_LEN, initialize_account3, initialize_mint2};

/// Highest annual management fee a manager may set (10%). `collect_fees` mints
/// shares to the manager and dilutes every depositor, so an uncapped fee would
/// let a manager drain the fund by configuration.
pub const MAX_FEE_BPS: u16 = 1_000;

/// Highest slippage tolerance a manager may set (10%). Caps how loose the
/// oracle-anchored swap bound in deposit/rebalance can be made.
pub const MAX_SLIPPAGE_BPS: u16 = 1_000;

/// Lowest rebalance threshold a manager may set, in basis points of the fund's
/// value (one percentage point). Every rebalance pays slippage, so a threshold
/// near zero would let anyone trade the fund on every small price move.
pub const MIN_REBALANCE_THRESHOLD_BPS: u16 = 100;

/// Highest rebalance threshold a manager may set (twenty percentage points).
/// Past that, the target weights stop describing what the fund holds.
pub const MAX_REBALANCE_THRESHOLD_BPS: u16 = 2_000;

/// The share mint's decimals.
const SHARE_DECIMALS: u8 = 6;

#[derive(Accounts)]
#[data(InitializeFundArgs)]
pub struct InitializeFundAccountConstraints {
    #[account(mut)]
    pub manager: Signer,

    // Mints and token accounts are `InterfaceAccount`s: Quasar 0.2.0's IDL
    // build cannot describe the classic layout's `COption` fields.
    // `Program<Token>` still limits every call to classic SPL Token.
    pub usdc_mint: InterfaceAccount<Mint>,

    pub registry: Account<Registry>,

    #[account(init(payer = manager), seeds(data.index))]
    pub fund: Pda<Account<Fund>>,

    // The share mint and the USDC vault sit at PDAs of the fund. Quasar
    // 0.2.0's `init(..), mint(..)` and `init(..), token(..)` take no `seeds`,
    // so `seeds(fund)` only checks each address here, and the handler creates
    // and initializes both with hand-built calls.
    #[account(mut, seeds(fund))]
    pub share_mint: Pda<UncheckedAccount, ShareMintPda>,

    #[account(mut, seeds(fund))]
    pub vault_usdc: Pda<UncheckedAccount, UsdcVaultPda>,

    pub rent: Sysvar<Rent>,
    pub token_program: Program<Token>,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
pub fn handle_initialize_fund(
    accounts: &mut InitializeFundAccountConstraints,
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

    let now = Clock::get()?.unix_timestamp;
    let fund = *accounts.fund.address();
    let rent = RentSource::new(Some(accounts.rent.entry()));

    // The share mint: six decimals, the fund as its mint authority, and no
    // freeze authority.
    let share_mint_signer = ShareMintPda::seeds(&fund).with_bump(accounts.share_mint.bump());
    system::create(
        &accounts.system_program,
        &accounts.manager,
        &mut accounts.share_mint,
        MINT_LEN,
        &Token::ID,
        Some(&share_mint_signer),
        &rent,
    )?;
    initialize_mint2(
        &accounts.token_program,
        &mut accounts.share_mint,
        SHARE_DECIMALS,
        &fund,
    )
    .invoke()?;

    // The USDC vault: a token account of the USDC mint owned by the fund.
    let vault_signer = UsdcVaultPda::seeds(&fund).with_bump(accounts.vault_usdc.bump());
    system::create(
        &accounts.system_program,
        &accounts.manager,
        &mut accounts.vault_usdc,
        TOKEN_ACCOUNT_LEN,
        &Token::ID,
        Some(&vault_signer),
        &rent,
    )?;
    initialize_account3(
        &accounts.token_program,
        &mut accounts.vault_usdc,
        &accounts.usdc_mint,
        &fund,
    )
    .invoke()?;

    let bump = accounts.fund.bump();
    accounts.fund.set_inner(&Fund {
        index,
        manager: *accounts.manager.address(),
        registry: *accounts.registry.address(),
        share_mint: *accounts.share_mint.address(),
        usdc_mint: *accounts.usdc_mint.address(),
        usdc_decimals: accounts.usdc_mint.decimals(),
        swap_router,
        fee_bps,
        max_slippage_bps,
        rebalance_threshold_bps,
        total_shares: 0,
        usdc_holdings: 0,
        asset_holdings: [0; 128],
        last_fee_accrual_timestamp: now,
        asset_count: 0,
        total_weight_bps: 0,
        bump,
    })
}
