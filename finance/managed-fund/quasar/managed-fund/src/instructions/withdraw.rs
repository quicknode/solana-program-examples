use quasar_lang::prelude::*;
use quasar_spl::prelude::*;

use crate::basket::{BasketAccounts, present};
use crate::errors::FundError;
use crate::oracle::{read_mint_decimals, read_token_mint_and_owner};
use crate::state::{
    Fund, MAX_ASSETS, ShareMintPda, UsdcVaultPda, load_asset_config, read_asset_holdings,
    write_asset_holdings,
};
use crate::token_calls::transfer_checked;

/// remaining_accounts arrive as, per asset index 0..asset_count:
///   [asset_config, vault, mint, user_token_account]
const ACCOUNTS_PER_ASSET: usize = 4;

#[derive(Accounts)]
pub struct WithdrawAccountConstraints {
    #[account(mut)]
    pub user: Signer,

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
    pub user_share_account: InterfaceAccount<TokenAccount>,

    #[account(mut)]
    pub user_usdc_account: InterfaceAccount<TokenAccount>,

    #[account(mut, seeds(fund))]
    pub vault_usdc: Pda<InterfaceAccount<TokenAccount>, UsdcVaultPda>,

    pub token_program: Program<Token>,
    pub system_program: Program<SystemProgram>,

    /// For each asset index 0..asset_count, in order: asset_config, vault,
    /// mint, user_token_account. The client marks each vault and user token
    /// account writable; the generated client passes remaining accounts
    /// read-only.
    pub basket: Remaining<UncheckedAccount>,
}

#[inline(always)]
pub fn handle_withdraw(
    accounts: &mut WithdrawAccountConstraints,
    shares_to_burn: u64,
    min_usdc_out: u64,
) -> Result<()> {
    require!(shares_to_burn > 0, FundError::ZeroShares);

    let total_shares = accounts.fund.total_shares();
    require!(total_shares > 0, FundError::ZeroTotalShares);

    let asset_count = accounts.fund.asset_count() as usize;
    let mut basket =
        BasketAccounts::<ACCOUNTS_PER_ASSET>::collect(&mut accounts.basket, asset_count)?;

    let usdc_decimals = accounts.usdc_mint.decimals();
    let fund_index = accounts.fund.index();
    let fund_bump = accounts.fund.bump();
    let fund_key = *accounts.fund.address();
    let user_key = *accounts.user.address();

    // The USDC leg is paid to the withdrawing holder, as each asset leg is
    // below. `(*account).owner()` is the token account's owner field;
    // `account.owner()` would be the Token program that owns the account.
    require!(
        *(*accounts.user_usdc_account).owner() == user_key,
        FundError::InvalidRecipient
    );
    require!(
        accounts.user_usdc_account.mint() == accounts.usdc_mint.address(),
        FundError::InvalidRecipient
    );

    let shares_u128 = shares_to_burn as u128;
    let total_u128 = total_shares as u128;

    // Every leg is a proportion of the holdings the program has recorded, not of
    // the vault's token balance, so tokens donated into a vault are never paid
    // out. Floored in the fund's favour.
    let proportion = |holding: u64| -> Result<u64> {
        (holding as u128)
            .checked_mul(shares_u128)
            .ok_or(FundError::MathOverflow)?
            .checked_div(total_u128)
            .ok_or(FundError::MathOverflow)?
            .try_into()
            .map_err(|_| FundError::MathOverflow.into())
    };
    let usdc_holdings = accounts.fund.usdc_holdings();
    let amount_usdc = proportion(usdc_holdings)?;
    require!(amount_usdc >= min_usdc_out, FundError::UsdcSlippage);
    let mut asset_holdings = read_asset_holdings(accounts.fund.asset_holdings());
    let mut asset_amounts = [0u64; MAX_ASSETS as usize];
    for (index, amount) in asset_amounts.iter_mut().enumerate().take(asset_count) {
        *amount = proportion(asset_holdings[index])?;
    }

    // Shrink the share supply and the recorded holdings by the withdrawn slice.
    accounts.fund.set_total_shares(
        total_shares
            .checked_sub(shares_to_burn)
            .ok_or(FundError::MathOverflow)?,
    )?;
    accounts.fund.set_usdc_holdings(
        usdc_holdings
            .checked_sub(amount_usdc)
            .ok_or(FundError::MathOverflow)?,
    )?;
    for (index, amount) in asset_amounts.iter().enumerate().take(asset_count) {
        asset_holdings[index] = asset_holdings[index]
            .checked_sub(*amount)
            .ok_or(FundError::MathOverflow)?;
    }
    accounts
        .fund
        .set_asset_holdings(&write_asset_holdings(&asset_holdings))?;

    let seeds = Fund::seeds(&fund_index).with_bump(fund_bump);

    // Burn the user's shares (user signs).
    token::burn(
        &accounts.token_program,
        &mut accounts.user_share_account,
        &mut accounts.share_mint,
        &accounts.user,
        shares_to_burn,
    )
    .invoke()?;

    // USDC payout (fund PDA signs).
    if amount_usdc > 0 {
        transfer_checked(
            &accounts.token_program,
            &mut accounts.vault_usdc,
            &accounts.usdc_mint,
            &mut accounts.user_usdc_account,
            &accounts.fund,
            amount_usdc,
            usdc_decimals,
        )
        .invoke_signed(&seeds)?;
    }

    // Each basket asset, paid in kind, proportional to shares burned.
    for (i, &amount) in asset_amounts.iter().enumerate().take(asset_count) {
        let [config, vault, mint, recipient] = basket.asset(i)?;
        let config = load_asset_config(present(config)?)?;
        let vault = present(vault)?;
        let mint = present(mint)?;
        let recipient = present(recipient)?;
        require!(config.fund == fund_key, FundError::InvalidAssetAccount);
        require!(config.index as usize == i, FundError::InvalidAssetAccount);
        require!(
            *vault.address() == config.vault,
            FundError::InvalidAssetAccount
        );
        require!(
            *mint.address() == config.mint,
            FundError::InvalidAssetAccount
        );

        let (recipient_mint, recipient_owner) = read_token_mint_and_owner(recipient)?;
        require!(recipient_owner == user_key, FundError::InvalidRecipient);
        require!(recipient_mint == config.mint, FundError::InvalidRecipient);

        if amount > 0 {
            let decimals = read_mint_decimals(mint)?;
            transfer_checked(
                &accounts.token_program,
                vault,
                mint,
                recipient,
                &accounts.fund,
                amount,
                decimals,
            )
            .invoke_signed(&seeds)?;
        }
    }

    Ok(())
}
