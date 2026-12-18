use quasar_lang::{
    cpi::{Cpi, CpiAccount},
    prelude::*,
};
use quasar_spl::prelude::*;

use crate::basket::{BasketAccounts, present};
use crate::errors::FundError;
use crate::oracle::{
    OraclePrice, asset_value_in_usdc, asset_value_share_in_usdc_rounded_up, load_price,
    read_token_amount, usdc_to_asset_amount,
};
use crate::router::{RouterProgram, swap_data};
use crate::state::{
    AssetConfig, Fund, MAX_ASSETS, UsdcVaultPda, load_asset_config, read_asset_holdings,
    write_asset_holdings,
};

const ROUTER_SWAP_USDC_FOR_ASSET: u8 = 2;
const ROUTER_SWAP_ASSET_FOR_USDC: u8 = 3;
/// remaining_accounts arrive as, per asset index 0..asset_count:
///   [asset_config, vault, asset_mint, asset_rate, price_feed]
const ACCOUNTS_PER_ASSET: usize = 5;

#[derive(Accounts)]
pub struct RebalanceAccountConstraints {
    /// Anyone. The program computes the trade from the oracle and the target
    /// weights, so the caller chooses nothing but which pair to restore, and
    /// pays the transaction fee.
    pub caller: Signer,

    #[account(
        mut,
        seeds(fund.index(), bump = fund.bump()),
        has_one(usdc_mint @ FundError::InvalidUsdcMint),
    )]
    pub fund: Pda<Account<Fund>>,

    // Mints and token accounts are `InterfaceAccount`s: Quasar 0.2.0's IDL
    // build cannot describe the classic layout's `COption` fields.
    pub usdc_mint: InterfaceAccount<Mint>,

    #[account(mut, seeds(fund))]
    pub vault_usdc: Pda<InterfaceAccount<TokenAccount>, UsdcVaultPda>,

    /// Router config PDA; it owns the treasury and signs the router's token CPIs.
    #[account(mut)]
    pub router_config: UncheckedAccount,
    #[account(mut)]
    pub router_usdc_treasury: UncheckedAccount,
    /// The swap router program, verified against the fund's stored router.
    pub swap_router_program: RouterProgram,

    pub token_program: Program<Token>,
    pub system_program: Program<SystemProgram>,

    /// For each asset index 0..asset_count, in order: asset_config, vault,
    /// asset_mint, asset_rate, price_feed, the same layout as deposit. Every
    /// asset is valued, so the targets are shares of the whole fund. The
    /// client marks each vault and asset mint writable; the generated client
    /// passes remaining accounts read-only.
    pub basket: Remaining<UncheckedAccount>,
}

/// Restore one pair of assets toward their target weights. The asset at
/// `sell_index` must sit above its target by at least the fund's
/// `rebalance_threshold_bps` of the fund's value (or be retired, at weight zero,
/// and still held); the asset at `buy_index` must sit below its target. The
/// trade is the smaller of the two gaps, so it never pushes either asset past
/// its target, and a second call straight after finds nothing to do. That is
/// what lets anyone call it: no caller can choose a trade size, and none can
/// trade a fund that has not drifted.
#[inline(always)]
pub fn handle_rebalance(
    accounts: &mut RebalanceAccountConstraints,
    sell_index: u8,
    buy_index: u8,
) -> Result<()> {
    require!(sell_index != buy_index, FundError::SameMint);

    let fund_key = *accounts.fund.address();
    let fund_index = accounts.fund.index();
    let fund_bump = accounts.fund.bump();
    let slip = (10_000 - accounts.fund.max_slippage_bps()) as u128;
    let threshold_bps = accounts.fund.rebalance_threshold_bps() as u128;
    let usdc_decimals = accounts.fund.usdc_decimals();
    let asset_count = accounts.fund.asset_count() as usize;
    require!(
        accounts.swap_router_program.address() == accounts.fund.swap_router(),
        FundError::InvalidSwapRouter
    );
    // Recorded holdings, never vault balances: tokens donated into a vault
    // cannot make an asset look over its target and force a trade.
    let mut usdc_holdings = accounts.fund.usdc_holdings();
    let mut asset_holdings = read_asset_holdings(accounts.fund.asset_holdings());

    let sell = sell_index as usize;
    let buy = buy_index as usize;
    require!(
        sell < asset_count && buy < asset_count,
        FundError::InvalidAssetAccount
    );

    // Exactly five accounts per asset - no more, no less - so no asset can be
    // omitted from the valuation.
    let mut basket =
        BasketAccounts::<ACCOUNTS_PER_ASSET>::collect(&mut accounts.basket, asset_count)?;
    require!(
        basket.is_complete(asset_count),
        FundError::IncompleteAssetAccounts
    );

    let now = Clock::get()?.unix_timestamp;

    // Value every asset, exactly as deposit does.
    let mut nav: u128 = usdc_holdings as u128;
    let mut values = [0u128; MAX_ASSETS as usize];
    let mut sell_asset: Option<(AssetConfig, OraclePrice)> = None;
    let mut buy_asset: Option<(AssetConfig, OraclePrice)> = None;
    for (index, value) in values.iter_mut().enumerate().take(asset_count) {
        let [config, vault, mint, _, feed] = basket.asset(index)?;
        let config = load_asset_config(present(config)?)?;
        let vault = present(vault)?;
        let mint = present(mint)?;
        let feed = present(feed)?;
        require!(config.fund == fund_key, FundError::InvalidAssetAccount);
        require!(
            config.index as usize == index,
            FundError::InvalidAssetAccount
        );
        require!(
            *vault.address() == config.vault,
            FundError::InvalidAssetAccount
        );
        require!(
            *mint.address() == config.mint,
            FundError::InvalidAssetAccount
        );

        let price = load_price(feed, &config.price_feed, now)?;
        *value = asset_value_in_usdc(
            asset_holdings[index] as u128,
            price,
            config.decimals,
            usdc_decimals,
        )?;
        nav = nav.checked_add(*value).ok_or(FundError::MathOverflow)?;

        if index == sell {
            sell_asset = Some((config, price));
        } else if index == buy {
            buy_asset = Some((config, price));
        }
    }
    let (sell_config, sell_price) = sell_asset.ok_or(FundError::InvalidAssetAccount)?;
    let (buy_config, buy_price) = buy_asset.ok_or(FundError::InvalidAssetAccount)?;

    let target = |weight_bps: u16| -> Result<u128> {
        nav.checked_mul(weight_bps as u128)
            .ok_or(FundError::MathOverflow)?
            .checked_div(10_000)
            .ok_or_else(|| FundError::MathOverflow.into())
    };

    // The sell side: how far above its target the asset sits. A retired asset
    // may always be sold down; any other only once the gap reaches the
    // threshold, so the fund does not trade on every small price move.
    let excess = values[sell].saturating_sub(target(sell_config.weight_bps)?);
    let threshold_value = nav
        .checked_mul(threshold_bps)
        .ok_or(FundError::MathOverflow)?
        .checked_div(10_000)
        .ok_or(FundError::MathOverflow)?;
    require!(
        excess > 0 && (sell_config.weight_bps == 0 || excess >= threshold_value),
        FundError::DriftBelowThreshold
    );

    // The buy side: how far below its target the asset sits.
    let shortfall = target(buy_config.weight_bps)?.saturating_sub(values[buy]);
    require!(shortfall > 0, FundError::NotUnderweight);

    // Trade the smaller gap, so neither asset ends up past its target.
    let trade_value = excess.min(shortfall);
    let sell_amount: u64 =
        usdc_to_asset_amount(trade_value, sell_price, sell_config.decimals, usdc_decimals)?
            .try_into()
            .map_err(|_| FundError::MathOverflow)?;
    require!(sell_amount > 0, FundError::DriftBelowThreshold);
    require!(
        sell_amount <= asset_holdings[sell],
        FundError::InsufficientHoldings
    );

    // Sell leg floor: USDC out within slippage of the oracle value of what is
    // sold, rounded up in the fund's favour so the floor is never looser than
    // the tolerance.
    let minimum_usdc_from_sell: u64 = asset_value_share_in_usdc_rounded_up(
        sell_amount as u128,
        sell_price,
        sell_config.decimals,
        usdc_decimals,
        slip,
    )?
    .try_into()
    .map_err(|_| FundError::MathOverflow)?;

    let seeds = Fund::seeds(&fund_index).with_bump(fund_bump);

    // Step 1: sell the over-weight asset for USDC. Router `swap_asset_for_usdc`
    // order: caller, router_config, asset_rate, usdc_mint, asset_mint,
    // caller_asset_account, caller_usdc_account, router_usdc_treasury,
    // token_program.
    let [_, vault_sell, mint_sell, rate_sell, _] = basket.asset(sell)?;
    let vault_sell = present(vault_sell)?;
    let mint_sell = present(mint_sell)?;
    let rate_sell = present(rate_sell)?;
    let sell_before = read_token_amount(vault_sell)?;
    let usdc_before_sell = accounts.vault_usdc.amount();
    Cpi::new(
        &accounts.swap_router_program,
        [
            CpiAccount::readonly(&accounts.fund).signer(),
            CpiAccount::readonly(&accounts.router_config),
            CpiAccount::readonly(rate_sell),
            CpiAccount::readonly(&accounts.usdc_mint),
            CpiAccount::writable(mint_sell),
            CpiAccount::writable(vault_sell),
            CpiAccount::writable(&mut accounts.vault_usdc),
            CpiAccount::writable(&mut accounts.router_usdc_treasury),
            CpiAccount::readonly(&accounts.token_program),
        ],
        swap_data(
            ROUTER_SWAP_ASSET_FOR_USDC,
            sell_amount,
            minimum_usdc_from_sell,
        ),
    )
    .invoke_signed(&seeds)?;
    accounts.vault_usdc.reload()?;

    // Record what the swap actually moved, measured on the vaults.
    let sold = sell_before
        .checked_sub(read_token_amount(vault_sell)?)
        .ok_or(FundError::MathOverflow)?;
    let usdc_after_sell = accounts.vault_usdc.amount();
    let usdc_received = usdc_after_sell
        .checked_sub(usdc_before_sell)
        .ok_or(FundError::MathOverflow)?;
    asset_holdings[sell] = asset_holdings[sell]
        .checked_sub(sold)
        .ok_or(FundError::InsufficientHoldings)?;
    usdc_holdings = usdc_holdings
        .checked_add(usdc_received)
        .ok_or(FundError::MathOverflow)?;

    // Step 2: spend exactly what the sale brought in on the under-weight asset.
    // Donated USDC in the vault is never spent, because only the sale's proceeds
    // are invested.
    let usdc_to_invest = usdc_received;
    let minimum_buy_amount: u64 = usdc_to_asset_amount(
        usdc_to_invest as u128,
        buy_price,
        buy_config.decimals,
        usdc_decimals,
    )?
    .checked_mul(slip)
    .ok_or(FundError::MathOverflow)?
    .checked_div(10_000)
    .ok_or(FundError::MathOverflow)?
    .try_into()
    .map_err(|_| FundError::MathOverflow)?;

    // Router `swap_usdc_for_asset` order: caller, router_config, asset_rate,
    // usdc_mint, asset_mint, caller_usdc_account, caller_asset_account,
    // router_usdc_treasury, token_program.
    let [_, vault_buy, mint_buy, rate_buy, _] = basket.asset(buy)?;
    let vault_buy = present(vault_buy)?;
    let mint_buy = present(mint_buy)?;
    let rate_buy = present(rate_buy)?;
    let buy_before = read_token_amount(vault_buy)?;
    Cpi::new(
        &accounts.swap_router_program,
        [
            CpiAccount::readonly(&accounts.fund).signer(),
            CpiAccount::readonly(&accounts.router_config),
            CpiAccount::readonly(rate_buy),
            CpiAccount::readonly(&accounts.usdc_mint),
            CpiAccount::writable(mint_buy),
            CpiAccount::writable(&mut accounts.vault_usdc),
            CpiAccount::writable(vault_buy),
            CpiAccount::writable(&mut accounts.router_usdc_treasury),
            CpiAccount::readonly(&accounts.token_program),
        ],
        swap_data(
            ROUTER_SWAP_USDC_FOR_ASSET,
            usdc_to_invest,
            minimum_buy_amount,
        ),
    )
    .invoke_signed(&seeds)?;
    accounts.vault_usdc.reload()?;

    let bought = read_token_amount(vault_buy)?
        .checked_sub(buy_before)
        .ok_or(FundError::MathOverflow)?;
    let usdc_spent = usdc_after_sell
        .checked_sub(accounts.vault_usdc.amount())
        .ok_or(FundError::MathOverflow)?;
    asset_holdings[buy] = asset_holdings[buy]
        .checked_add(bought)
        .ok_or(FundError::MathOverflow)?;
    usdc_holdings = usdc_holdings
        .checked_sub(usdc_spent)
        .ok_or(FundError::InsufficientHoldings)?;
    accounts.fund.set_usdc_holdings(usdc_holdings)?;
    accounts
        .fund
        .set_asset_holdings(&write_asset_holdings(&asset_holdings))?;

    Ok(())
}
