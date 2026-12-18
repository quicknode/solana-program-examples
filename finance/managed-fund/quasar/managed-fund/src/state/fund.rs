use quasar_lang::prelude::*;

use crate::errors::FundError;

pub const FUND_SEED: &[u8] = b"fund";
pub const ASSET_CONFIG_SEED: &[u8] = b"asset";

/// Largest number of basket assets one fund can hold. Each asset is its own
/// account, so this is not a storage limit; it bounds how many accounts a
/// deposit or withdraw (which reference every asset at once) must pass in a
/// single transaction.
pub const MAX_ASSETS: u8 = 16;

/// Shares withheld from a fund's first deposit and never minted to anyone. The
/// first depositor receives `deposit - MINIMUM_SHARES` shares while
/// `Fund::total_shares` counts the whole deposit, the convention Uniswap V2
/// uses, so the withheld shares belong to nobody and their slice of the fund
/// never leaves.
///
/// Recorded holdings already keep a transfer straight into a vault out of the
/// share price. This closes the same attack made through `deposit` itself:
/// with a supply of one share, a deposit worth just under that share mints
/// nothing and is recorded, so the share's price doubles at no cost to the
/// holder of the whole supply, until the next depositor's USDC mints zero
/// shares. With these shares outstanding the supply never falls below
/// `MINIMUM_SHARES`, and whoever raises the share price pays that many times
/// the increase to shares they cannot redeem.
pub const MINIMUM_SHARES: u64 = 1_000;

/// Bytes of `Fund::asset_holdings`: one little-endian u64 per asset index.
pub const ASSET_HOLDINGS_BYTES: usize = MAX_ASSETS as usize * 8;

/// Decode `Fund::asset_holdings` into one amount per asset index.
pub fn read_asset_holdings(bytes: &[u8; ASSET_HOLDINGS_BYTES]) -> [u64; MAX_ASSETS as usize] {
    let mut holdings = [0u64; MAX_ASSETS as usize];
    for (index, holding) in holdings.iter_mut().enumerate() {
        let start = index * 8;
        let mut word = [0u8; 8];
        word.copy_from_slice(&bytes[start..start + 8]);
        *holding = u64::from_le_bytes(word);
    }
    holdings
}

/// Encode one amount per asset index into `Fund::asset_holdings`.
pub fn write_asset_holdings(holdings: &[u64; MAX_ASSETS as usize]) -> [u8; ASSET_HOLDINGS_BYTES] {
    let mut bytes = [0u8; ASSET_HOLDINGS_BYTES];
    for (index, holding) in holdings.iter().enumerate() {
        let start = index * 8;
        bytes[start..start + 8].copy_from_slice(&holding.to_le_bytes());
    }
    bytes
}

/// One fund (basket). PDA `["fund", index]`, addressed by a
/// caller-chosen counter rather than the manager's key. The index is stored so
/// every handler can re-derive the PDA to sign for the vaults and share mint.
#[account(discriminator = 3, set_inner)]
#[seeds(b"fund", index: u64)]
pub struct Fund {
    pub index: u64,
    pub manager: Address,
    pub registry: Address,
    pub share_mint: Address,
    pub usdc_mint: Address,
    /// The USDC mint's decimals, read from the mint at creation. Valuation
    /// scales every asset into these minor units.
    pub usdc_decimals: u8,
    pub swap_router: Address,
    pub fee_bps: u16,
    pub max_slippage_bps: u16,
    /// How far, in basis points of the fund's value, an asset must sit above its
    /// target weight before `rebalance` may sell it. Set at creation within
    /// MIN/MAX_REBALANCE_THRESHOLD_BPS and never changed, so nobody can lower it
    /// later to trade the fund on every small price move.
    pub rebalance_threshold_bps: u16,
    pub total_shares: u64,
    /// USDC the program has accounted for in the USDC vault: deposits in, swap
    /// spending and withdrawals out. Share prices and payouts use this, never the
    /// vault's token balance, so USDC transferred straight into the vault
    /// (a donation) is ignored rather than counted as fund value.
    pub usdc_holdings: u64,
    /// Each asset's accounted-for amount, indexed by asset index: swap output in,
    /// swap input and withdrawals out. Like `usdc_holdings`, it ignores tokens
    /// transferred straight into a vault. Always <= that vault's token balance.
    /// Stored as little-endian u64s because zero-copy accounts hold byte arrays
    /// only; read and write it with `read_asset_holdings` and
    /// `write_asset_holdings`.
    pub asset_holdings: [u8; ASSET_HOLDINGS_BYTES],
    pub last_fee_accrual_timestamp: i64,
    pub asset_count: u8,
    pub total_weight_bps: u16,
    pub bump: u8,
}

/// One basket asset. PDA `["asset", fund, index]`, so the full set is the
/// contiguous range `0..asset_count`: any handler computing net asset value
/// re-derives every index and refuses to proceed if an asset account is missing.
#[account(discriminator = 4, set_inner)]
#[seeds(b"asset", fund: Address, index: u8)]
pub struct AssetConfig {
    pub fund: Address,
    pub index: u8,
    pub mint: Address,
    /// The asset mint's decimals, read from the mint when the asset is added.
    /// Valuation scales by them, so a basket can mix assets of any precision.
    pub decimals: u8,
    /// Price feed account, copied from the registry's ApprovedAsset at add time
    /// so the manager cannot substitute a feed they control.
    pub price_feed: Address,
    /// Fund-owned token account holding this asset.
    pub vault: Address,
    /// Target share of the fund's value in basis points. deposit deploys at these
    /// weights (the sum across assets must reach 10000 before deposits open), and
    /// rebalance restores them once prices drift past the fund's threshold.
    pub weight_bps: u16,
    pub bump: u8,
}

/// PDA marker for a fund's share mint: `["share_mint", fund]`.
#[derive(Seeds)]
#[seeds(b"share_mint", fund: Address)]
pub struct ShareMintPda;

/// PDA marker for a fund's USDC vault: `["usdc_vault", fund]`.
#[derive(Seeds)]
#[seeds(b"usdc_vault", fund: Address)]
pub struct UsdcVaultPda;

/// PDA marker for one asset's vault: `["asset_vault", fund, index]`.
#[derive(Seeds)]
#[seeds(b"asset_vault", fund: Address, index: u8)]
pub struct AssetVaultPda;

pub fn snapshot_fund(fund: &Account<Fund>) -> FundInner {
    FundInner {
        index: u64::from(fund.index),
        manager: fund.manager,
        registry: fund.registry,
        share_mint: fund.share_mint,
        usdc_mint: fund.usdc_mint,
        usdc_decimals: fund.usdc_decimals,
        swap_router: fund.swap_router,
        fee_bps: u16::from(fund.fee_bps),
        max_slippage_bps: u16::from(fund.max_slippage_bps),
        rebalance_threshold_bps: u16::from(fund.rebalance_threshold_bps),
        total_shares: u64::from(fund.total_shares),
        usdc_holdings: u64::from(fund.usdc_holdings),
        asset_holdings: fund.asset_holdings,
        last_fee_accrual_timestamp: i64::from(fund.last_fee_accrual_timestamp),
        asset_count: fund.asset_count,
        total_weight_bps: u16::from(fund.total_weight_bps),
        bump: fund.bump,
    }
}

/// Read-only view of one asset config's fields, used both for declared accounts
/// and for configs passed via remaining accounts.
pub struct AssetConfigView {
    pub fund: Address,
    pub index: u8,
    pub mint: Address,
    pub decimals: u8,
    pub price_feed: Address,
    pub vault: Address,
    pub weight_bps: u16,
}

/// Validate a remaining-account AssetConfig (owner + discriminator) and copy its
/// fields out. Mirrors the Anchor build's `AssetConfig::load_checked`.
pub fn load_asset_config(view: &AccountView) -> Result<AssetConfigView, ProgramError> {
    let account = Account::<AssetConfig>::from_account_view(view)
        .map_err(|_| ProgramError::from(FundError::InvalidAssetAccount))?;
    Ok(AssetConfigView {
        fund: account.fund,
        index: account.index,
        mint: account.mint,
        decimals: account.decimals,
        price_feed: account.price_feed,
        vault: account.vault,
        weight_bps: u16::from(account.weight_bps),
    })
}
