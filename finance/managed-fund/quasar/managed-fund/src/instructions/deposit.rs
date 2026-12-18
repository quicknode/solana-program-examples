use quasar_lang::cpi::Seed;
use quasar_lang::prelude::*;
use quasar_lang::remaining::RemainingAccounts;
use quasar_lang::sysvars::Sysvar as _;
use quasar_spl::prelude::*;

use crate::errors::FundError;
use crate::oracle::{
    asset_value_in_usdc, asset_value_in_usdc_rounded_up, load_price, read_token_amount,
    usdc_to_asset_amount,
};
use crate::state::{
    load_asset_config, read_asset_holdings, snapshot_fund, write_asset_holdings, Fund,
    ShareMintPda, UsdcVaultPda, FUND_SEED, MINIMUM_SHARES,
};

/// Discriminator of the router's `swap_usdc_for_asset` instruction.
const ROUTER_SWAP_USDC_FOR_ASSET: u8 = 2;
/// One `swap_usdc_for_asset` CPI: 9 accounts, 17 data bytes (disc + 2 u64).
const SWAP_ACCOUNTS: usize = 9;
const SWAP_DATA_LEN: usize = 17;
/// remaining_accounts arrive as, per asset index 0..asset_count:
///   [asset_config, vault, asset_mint, asset_rate, price_feed]
const ACCOUNTS_PER_ASSET: usize = 5;

#[derive(Accounts)]
pub struct DepositAccountConstraints {
    #[account(mut)]
    pub depositor: Signer,

    #[account(
        mut,
        address = Fund::seeds(fund.index.into()),
        has_one(usdc_mint) @ FundError::InvalidUsdcMint,
    )]
    pub fund: Account<Fund>,

    #[account(mut, address = ShareMintPda::seeds(fund.address()))]
    pub share_mint: InterfaceAccount<Mint>,

    pub usdc_mint: Account<Mint>,

    #[account(mut)]
    pub depositor_usdc_account: Account<Token>,

    // The depositor's share account. Must already exist and be owned by the
    // depositor (verified before shares are minted).
    #[account(mut)]
    pub depositor_share_account: Account<Token>,

    #[account(mut, address = UsdcVaultPda::seeds(fund.address()))]
    pub vault_usdc: InterfaceAccount<Token>,

    /// Router config PDA (mock-swap-router); it owns the treasury and signs the
    /// router's token CPIs.
    #[account(mut)]
    pub router_config: UncheckedAccount,
    /// Router USDC treasury, owned by the router config account.
    #[account(mut)]
    pub router_usdc_treasury: UncheckedAccount,
    /// The swap router program, verified against the fund's stored router.
    pub swap_router_program: UncheckedAccount,

    pub token_program: Program<TokenProgram>,
    pub system_program: Program<SystemProgram>,
}

pub(crate) fn get_view<'a>(
    remaining: &RemainingAccounts<'a>,
    index: usize,
) -> Result<AccountView, ProgramError> {
    let account = remaining
        .get(index)?
        .ok_or(FundError::IncompleteAssetAccounts)?;
    // SAFETY: forwarded/read-only; no mutable alias is taken across these views.
    Ok(unsafe { account.as_account_view_unchecked() }.clone())
}

#[inline(always)]
pub fn handle_deposit(
    accounts: &mut DepositAccountConstraints,
    remaining: RemainingAccounts<'_>,
    usdc_amount: u64,
    minimum_shares: u64,
) -> Result<(), ProgramError> {
    require!(usdc_amount > 0, FundError::ZeroDeposit);
    require!(
        u16::from(accounts.fund.total_weight_bps) == 10_000,
        FundError::FundNotFullyAllocated
    );

    let asset_count = accounts.fund.asset_count as usize;
    // Exactly five accounts per asset - no more, no less - so no asset can be
    // omitted from the NAV computation.
    require!(
        remaining.get(asset_count * ACCOUNTS_PER_ASSET)?.is_none(),
        FundError::IncompleteAssetAccounts
    );

    let total_shares = u64::from(accounts.fund.total_shares);
    let usdc_decimals = accounts.usdc_mint.decimals;
    let fund_index = u64::from(accounts.fund.index);
    let fund_bump = accounts.fund.bump;
    let fund_key = *accounts.fund.address();
    let max_slippage_bps = u16::from(accounts.fund.max_slippage_bps);
    let router_program_addr = *accounts.swap_router_program.to_account_view().address();

    require_keys_eq!(
        router_program_addr,
        accounts.fund.swap_router,
        FundError::InvalidSwapRouter
    );

    let now = i64::from(Clock::get()?.unix_timestamp);

    // The holdings the program has accounted for, not the vaults' token
    // balances: a donation straight into a vault changes a balance and none of
    // these, so it cannot move the share price.
    let snapshot = snapshot_fund(&accounts.fund);
    let mut usdc_holdings = snapshot.usdc_holdings;
    let mut asset_holdings = read_asset_holdings(&snapshot.asset_holdings);

    // Net asset value over the complete asset set.
    // Each asset is valued rounding up, so NAV is never understated and the
    // floored share count rounds against the depositor, not the holders.
    let mut nav: u128 = usdc_holdings as u128;
    for (index, &amount) in asset_holdings.iter().enumerate().take(asset_count) {
        let config_view = get_view(&remaining, index * ACCOUNTS_PER_ASSET)?;
        let vault_view = get_view(&remaining, index * ACCOUNTS_PER_ASSET + 1)?;
        let feed_view = get_view(&remaining, index * ACCOUNTS_PER_ASSET + 4)?;

        let config = load_asset_config(&config_view)?;
        require_keys_eq!(config.fund, fund_key, FundError::InvalidAssetAccount);
        require!(
            config.index as usize == index,
            FundError::InvalidAssetAccount
        );
        require_keys_eq!(
            *vault_view.address(),
            config.vault,
            FundError::InvalidAssetAccount
        );

        let price = load_price(&feed_view, &config.price_feed, now)?;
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
    accounts
        .token_program
        .transfer_checked(
            &accounts.depositor_usdc_account,
            &accounts.usdc_mint,
            &accounts.vault_usdc,
            &accounts.depositor,
            usdc_amount,
            usdc_decimals,
        )
        .invoke()?;

    let index_bytes = fund_index.to_le_bytes();
    let bump = [fund_bump];
    let seeds = [
        Seed::from(FUND_SEED),
        Seed::from(index_bytes.as_ref()),
        Seed::from(bump.as_ref()),
    ];

    // Deploy the deposit across the basket at its target weights, each leg
    // swapped through the router under an oracle-anchored slippage floor. The
    // fund PDA signs, since the USDC leaves a vault only it controls.
    for (index, holding) in asset_holdings.iter_mut().enumerate().take(asset_count) {
        let config_view = get_view(&remaining, index * ACCOUNTS_PER_ASSET)?;
        let vault_view = get_view(&remaining, index * ACCOUNTS_PER_ASSET + 1)?;
        let mint_view = get_view(&remaining, index * ACCOUNTS_PER_ASSET + 2)?;
        let rate_view = get_view(&remaining, index * ACCOUNTS_PER_ASSET + 3)?;
        let feed_view = get_view(&remaining, index * ACCOUNTS_PER_ASSET + 4)?;

        let config = load_asset_config(&config_view)?;
        require_keys_eq!(
            *mint_view.address(),
            config.mint,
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
        let price = load_price(&feed_view, &config.price_feed, now)?;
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
        let asset_before = read_token_amount(&vault_view)?;
        let usdc_before = accounts.vault_usdc.amount();

        let mut data = [0u8; SWAP_DATA_LEN];
        data[0] = ROUTER_SWAP_USDC_FOR_ASSET;
        data[1..9].copy_from_slice(&deploy_usdc.to_le_bytes());
        data[9..17].copy_from_slice(&minimum_asset_out.to_le_bytes());

        // Router `swap_usdc_for_asset` account order:
        //   caller, router_config, asset_rate, usdc_mint, asset_mint,
        //   caller_usdc_account, caller_asset_account, router_usdc_treasury,
        //   token_program.
        let mut cpi = CpiDynamic::<SWAP_ACCOUNTS, SWAP_DATA_LEN>::new(&router_program_addr);
        cpi.push_account(accounts.fund.to_account_view(), true, false)?;
        cpi.push_account(accounts.router_config.to_account_view(), false, false)?;
        cpi.push_account(&rate_view, false, false)?;
        cpi.push_account(accounts.usdc_mint.to_account_view(), false, false)?;
        cpi.push_account(&mint_view, false, true)?;
        cpi.push_account(accounts.vault_usdc.to_account_view(), false, true)?;
        cpi.push_account(&vault_view, false, true)?;
        cpi.push_account(accounts.router_usdc_treasury.to_account_view(), false, true)?;
        cpi.push_account(accounts.token_program.to_account_view(), false, false)?;
        cpi.set_data(&data)?;
        cpi.invoke_signed(&seeds)?;

        let asset_received = read_token_amount(&vault_view)?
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

    let mut fund = snapshot_fund(&accounts.fund);
    fund.total_shares = total_shares_after;
    fund.usdc_holdings = usdc_holdings;
    fund.asset_holdings = write_asset_holdings(&asset_holdings);
    accounts.fund.set_inner(fund);

    // Mint the shares last, with the fund PDA signing as the share-mint
    // authority; the depositor's share account must belong to the depositor.
    require_keys_eq!(
        accounts.depositor_share_account.owner,
        *accounts.depositor.address(),
        FundError::InvalidRecipient
    );
    accounts
        .token_program
        .mint_to(
            &accounts.share_mint,
            &accounts.depositor_share_account,
            &accounts.fund,
            shares_to_mint,
        )
        .invoke_signed(&seeds)?;

    Ok(())
}
