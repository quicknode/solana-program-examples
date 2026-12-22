use quasar_lang::{
    cpi::{Cpi, CpiAccount},
    prelude::*,
};
use quasar_spl::prelude::*;

use crate::basket::{BasketAccounts, present};
use crate::errors::FundError;
use crate::oracle::{
    asset_value_in_usdc, asset_value_in_usdc_rounded_up, load_price, read_token_amount,
    usdc_to_asset_amount,
};
use crate::router::{RouterProgram, swap_data};
use crate::state::{
    Fund, MINIMUM_SHARES, ShareMintPda, UsdcVaultPda, load_asset_config, read_asset_holdings,
    write_asset_holdings,
};
use crate::token_calls::transfer_checked;

/// Discriminator of the router's `swap_usdc_for_asset` instruction.
const ROUTER_SWAP_USDC_FOR_ASSET: u8 = 2;
/// remaining_accounts arrive as, per asset index 0..asset_count:
///   [asset_config, vault, asset_mint, asset_rate, price_feed]
const ACCOUNTS_PER_ASSET: usize = 5;

#[derive(Accounts)]
pub struct DepositAccountConstraints {
    #[account(mut)]
    pub depositor: Signer,

    #[account(
        mut,
        seeds(fund.index(), bump = fund.bump()),
        has_one(usdc_mint @ FundError::InvalidUsdcMint),
    )]
    pub fund: Pda<Account<Fund>>,

    #[account(mut, seeds(fund))]
    pub share_mint: Pda<InterfaceAccount<Mint>, ShareMintPda>,

    // Mints and token accounts are `InterfaceAccount`s: Quasar 0.2.0's IDL
    // build cannot describe the classic layout's `COption` fields.
    // `Program<Token>` still limits every call to classic SPL Token.
    pub usdc_mint: InterfaceAccount<Mint>,

    #[account(mut)]
    pub depositor_usdc_account: InterfaceAccount<TokenAccount>,

    // The depositor's share account. Must already exist and be owned by the
    // depositor (verified before shares are minted).
    #[account(mut)]
    pub depositor_share_account: InterfaceAccount<TokenAccount>,

    #[account(mut, seeds(fund))]
    pub vault_usdc: Pda<InterfaceAccount<TokenAccount>, UsdcVaultPda>,

    /// Router config PDA (mock-swap-router); it owns the treasury and signs the
    /// router's token CPIs.
    #[account(mut)]
    pub router_config: UncheckedAccount,
    /// Router USDC treasury, owned by the router config account.
    #[account(mut)]
    pub router_usdc_treasury: UncheckedAccount,
    /// The swap router program, verified against the fund's stored router.
    pub swap_router_program: RouterProgram,

    pub token_program: Program<Token>,
    pub system_program: Program<SystemProgram>,

    /// For each asset index 0..asset_count, in order: asset_config, vault,
    /// asset_mint, asset_rate, price_feed. The client marks each vault and
    /// asset mint writable, since the router's swap changes both; the
    /// generated client passes remaining accounts read-only.
    pub basket: Remaining<UncheckedAccount>,
}

#[inline(always)]
pub fn handle_deposit(
    accounts: &mut DepositAccountConstraints,
    usdc_amount: u64,
    minimum_shares: u64,
) -> Result<()> {
    require!(usdc_amount > 0, FundError::ZeroDeposit);
    require!(
        accounts.fund.total_weight_bps() == 10_000,
        FundError::FundNotFullyAllocated
    );

    let asset_count = accounts.fund.asset_count() as usize;
    // Exactly five accounts per asset - no more, no less - so no asset can be
    // omitted from the NAV computation.
    let mut basket =
        BasketAccounts::<ACCOUNTS_PER_ASSET>::collect(&mut accounts.basket, asset_count)?;

    let total_shares = accounts.fund.total_shares();
    let usdc_decimals = accounts.usdc_mint.decimals();
    let fund_index = accounts.fund.index();
    let fund_bump = accounts.fund.bump();
    let fund_key = *accounts.fund.address();
    let max_slippage_bps = accounts.fund.max_slippage_bps();

    require!(
        accounts.swap_router_program.address() == accounts.fund.swap_router(),
        FundError::InvalidSwapRouter
    );

    let now = Clock::get()?.unix_timestamp;

    // The holdings the program has accounted for, not the vaults' token
    // balances: a donation straight into a vault changes a balance and none of
    // these, so it cannot move the share price.
    let mut usdc_holdings = accounts.fund.usdc_holdings();
    let mut asset_holdings = read_asset_holdings(accounts.fund.asset_holdings());

    // Net asset value over the complete asset set.
    // Each asset is valued rounding up, so NAV is never understated and the
    // floored share count rounds against the depositor, not the holders.
    let mut nav: u128 = usdc_holdings as u128;
    for (index, &amount) in asset_holdings.iter().enumerate().take(asset_count) {
        let [config, vault, _, _, feed] = basket.asset(index)?;
        let config = load_asset_config(present(config)?)?;
        let vault = present(vault)?;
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

        let price = load_price(feed, &config.price_feed, now)?;
        nav = nav
            .checked_add(asset_value_in_usdc_rounded_up(
                amount as u128,
                price,
                config.decimals,
                usdc_decimals,
            )?)
            .ok_or(FundError::MathOverflow)?;
    }

    // What the swaps below add to the fund: the assets received, valued at
    // the oracle price, and the USDC they spend.
    let mut asset_value_added: u128 = 0;
    let mut usdc_spent_total: u64 = 0;

    usdc_holdings = usdc_holdings
        .checked_add(usdc_amount)
        .ok_or(FundError::MathOverflow)?;

    // Pull the depositor's USDC into the fund's USDC vault.
    transfer_checked(
        &accounts.token_program,
        &mut accounts.depositor_usdc_account,
        &accounts.usdc_mint,
        &mut accounts.vault_usdc,
        &accounts.depositor,
        usdc_amount,
        usdc_decimals,
    )
    .invoke()?;
    accounts.vault_usdc.reload()?;

    let seeds = Fund::seeds(&fund_index).with_bump(fund_bump);

    // Deploy the deposit across the basket at its target weights, each leg
    // swapped through the router under an oracle-anchored slippage floor. The
    // fund PDA signs, since the USDC leaves a vault only it controls.
    for (index, holding) in asset_holdings.iter_mut().enumerate().take(asset_count) {
        let [config, vault, mint, rate, feed] = basket.asset(index)?;
        let config = load_asset_config(present(config)?)?;
        let vault = present(vault)?;
        let mint = present(mint)?;
        let rate = present(rate)?;
        let feed = present(feed)?;
        require!(
            *mint.address() == config.mint,
            FundError::InvalidAssetAccount
        );

        if config.weight_bps == 0 {
            continue;
        }
        let deploy_usdc: u64 = (usdc_amount as u128)
            .checked_mul(config.weight_bps as u128)
            .ok_or(FundError::MathOverflow)?
            .checked_div(10_000)
            .ok_or(FundError::MathOverflow)?
            .try_into()
            .map_err(|_| FundError::MathOverflow)?;
        if deploy_usdc == 0 {
            continue;
        }

        // Oracle-anchored floor: expected_out is what deploy_usdc buys at the
        // Pyth price, allowed to fall short by at most max_slippage_bps.
        let price = load_price(feed, &config.price_feed, now)?;
        let expected_out =
            usdc_to_asset_amount(deploy_usdc as u128, price, config.decimals, usdc_decimals)?;
        let minimum_asset_out: u64 = expected_out
            .checked_mul((10_000 - max_slippage_bps) as u128)
            .ok_or(FundError::MathOverflow)?
            .checked_div(10_000)
            .ok_or(FundError::MathOverflow)?
            .try_into()
            .map_err(|_| FundError::MathOverflow)?;

        // Record what the swap actually moves, measured on the vaults, rather
        // than what was asked for.
        let asset_before = read_token_amount(vault)?;
        let usdc_before = accounts.vault_usdc.amount();

        // Router `swap_usdc_for_asset` account order:
        //   caller, router_config, asset_rate, usdc_mint, asset_mint,
        //   caller_usdc_account, caller_asset_account, router_usdc_treasury,
        //   token_program.
        Cpi::new(
            &accounts.swap_router_program,
            [
                CpiAccount::readonly(&accounts.fund).signer(),
                CpiAccount::readonly(&accounts.router_config),
                CpiAccount::readonly(rate),
                CpiAccount::readonly(&accounts.usdc_mint),
                CpiAccount::writable(mint),
                CpiAccount::writable(&mut accounts.vault_usdc),
                CpiAccount::writable(vault),
                CpiAccount::writable(&mut accounts.router_usdc_treasury),
                CpiAccount::readonly(&accounts.token_program),
            ],
            swap_data(ROUTER_SWAP_USDC_FOR_ASSET, deploy_usdc, minimum_asset_out),
        )
        .invoke_signed(&seeds)?;
        accounts.vault_usdc.reload()?;

        let asset_received = read_token_amount(vault)?
            .checked_sub(asset_before)
            .ok_or(FundError::MathOverflow)?;
        let usdc_spent = usdc_before
            .checked_sub(accounts.vault_usdc.amount())
            .ok_or(FundError::MathOverflow)?;
        // A leg that spends USDC and buys nothing would leave shares minted
        // against no recorded value, and every later deposit would divide by a
        // zero NAV. Refuse it: the deposit is too small for this basket.
        require!(asset_received > 0, FundError::DepositTooSmall);
        *holding = holding
            .checked_add(asset_received)
            .ok_or(FundError::MathOverflow)?;
        usdc_holdings = usdc_holdings
            .checked_sub(usdc_spent)
            .ok_or(FundError::MathOverflow)?;
        asset_value_added = asset_value_added
            .checked_add(asset_value_in_usdc(
                asset_received as u128,
                price,
                config.decimals,
                usdc_decimals,
            )?)
            .ok_or(FundError::MathOverflow)?;
        usdc_spent_total = usdc_spent_total
            .checked_add(usdc_spent)
            .ok_or(FundError::MathOverflow)?;
    }

    // Price the shares on what the deposit added to the fund, not on the USDC
    // the depositor sent. A swap can return less than the oracle price says
    // (up to `max_slippage_bps` less), and shares priced on the USDC sent
    // would spread that loss over every holder. `value_added` is each asset
    // received at its oracle price, rounded down, plus the USDC no swap spent.
    let usdc_unspent = usdc_amount
        .checked_sub(usdc_spent_total)
        .ok_or(FundError::MathOverflow)?;
    let value_added = asset_value_added
        .checked_add(usdc_unspent as u128)
        .ok_or(FundError::MathOverflow)?;

    // shares = value_added * total_shares / nav (floor), with `nav` the fund's
    // value before this deposit. The first deposit has no other holders to
    // protect and is priced 1:1 on the USDC sent, and MINIMUM_SHARES of it are
    // counted in the supply but minted to nobody, so the supply can never be
    // brought back down to a few shares.
    let (shares_to_mint, shares_issued): (u64, u64) = if total_shares == 0 {
        let shares_to_mint = usdc_amount
            .checked_sub(MINIMUM_SHARES)
            .ok_or(FundError::FirstDepositTooSmall)?;
        (shares_to_mint, usdc_amount)
    } else {
        let shares: u64 = value_added
            .checked_mul(total_shares as u128)
            .ok_or(FundError::MathOverflow)?
            .checked_div(nav)
            .ok_or(FundError::MathOverflow)?
            .try_into()
            .map_err(|_| FundError::MathOverflow)?;
        (shares, shares)
    };

    // A deposit worth less than one share would be recorded in the holdings and
    // mint nothing: the depositor's loss, and a way for whoever holds the supply
    // to raise the share price for free. Refuse it.
    require!(shares_to_mint > 0, FundError::ZeroSharesMinted);
    require!(shares_to_mint >= minimum_shares, FundError::SlippageTooHigh);
    let total_shares_after = total_shares
        .checked_add(shares_issued)
        .ok_or(FundError::MathOverflow)?;

    accounts.fund.set_total_shares(total_shares_after)?;
    accounts.fund.set_usdc_holdings(usdc_holdings)?;
    accounts
        .fund
        .set_asset_holdings(&write_asset_holdings(&asset_holdings))?;

    // Mint the shares last, with the fund PDA signing as the share-mint
    // authority; the depositor's share account must belong to the depositor.
    // `(*account).owner()` is the token account's owner field;
    // `account.owner()` would be the Token program that owns the account.
    require!(
        (*accounts.depositor_share_account).owner() == accounts.depositor.address(),
        FundError::InvalidRecipient
    );
    token::mint_to(
        &accounts.token_program,
        &mut accounts.share_mint,
        &mut accounts.depositor_share_account,
        &accounts.fund,
        shares_to_mint,
    )
    .invoke_signed(&seeds)?;

    Ok(())
}
