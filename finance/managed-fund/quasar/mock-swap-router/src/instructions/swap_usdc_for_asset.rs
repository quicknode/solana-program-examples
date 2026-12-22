use quasar_lang::prelude::*;
use quasar_spl::prelude::*;

use crate::errors::RouterError;
use crate::state::{AssetRate, RouterConfig, TreasuryPda};
use crate::token_calls::transfer_checked;

#[derive(Accounts)]
pub struct SwapUsdcForAssetAccountConstraints {
    // The caller - the managed-fund PDA when invoked via CPI (a PDA signer).
    pub caller: Signer,

    // Owns the USDC treasury and is the mint authority of every asset the
    // router mints; signs the mint below with its own seeds.
    #[account(seeds(bump = router_config.bump()))]
    pub router_config: Pda<Account<RouterConfig>>,

    pub asset_rate: Account<AssetRate>,

    pub usdc_mint: InterfaceAccount<Mint>,

    #[account(mut)]
    pub asset_mint: InterfaceAccount<Mint>,

    #[account(mut)]
    pub caller_usdc_account: InterfaceAccount<TokenAccount>,

    #[account(mut)]
    pub caller_asset_account: InterfaceAccount<TokenAccount>,

    #[account(mut, seeds())]
    pub router_usdc_treasury: Pda<InterfaceAccount<TokenAccount>, TreasuryPda>,

    pub token_program: Program<Token>,
}

#[inline(always)]
pub fn handle_swap_usdc_for_asset(
    accounts: &mut SwapUsdcForAssetAccountConstraints,
    usdc_amount_in: u64,
    minimum_asset_out: u64,
) -> Result<()> {
    require!(
        accounts.asset_rate.mint() == accounts.asset_mint.address(),
        RouterError::InvalidAssetMint
    );

    let rate = accounts.asset_rate.usdc_per_token();
    require!(rate > 0, RouterError::ZeroRate);

    // asset_out = usdc_amount_in * 10^asset_decimals / rate  (u128 intermediate,
    // caller gets the floor)
    let one_token = 10u128
        .checked_pow(accounts.asset_mint.decimals() as u32)
        .ok_or(RouterError::MathOverflow)?;
    let asset_out: u64 = (usdc_amount_in as u128)
        .checked_mul(one_token)
        .ok_or(RouterError::MathOverflow)?
        .checked_div(rate as u128)
        .ok_or(RouterError::MathOverflow)?
        .try_into()
        .map_err(|_| RouterError::MathOverflow)?;
    require!(
        asset_out >= minimum_asset_out,
        RouterError::SlippageExceeded
    );

    // USDC from caller to the router treasury (caller signs).
    let decimals = accounts.usdc_mint.decimals();
    transfer_checked(
        &accounts.token_program,
        &mut accounts.caller_usdc_account,
        &accounts.usdc_mint,
        &mut accounts.router_usdc_treasury,
        &accounts.caller,
        usdc_amount_in,
        decimals,
    )
    .invoke()?;

    // Mint asset tokens to the caller; the router config account is the mint
    // authority and signs.
    let seeds = RouterConfig::seeds().with_bump(accounts.router_config.bump());
    token::mint_to(
        &accounts.token_program,
        &mut accounts.asset_mint,
        &mut accounts.caller_asset_account,
        &accounts.router_config,
        asset_out,
    )
    .invoke_signed(&seeds)?;

    Ok(())
}
