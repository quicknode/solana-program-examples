use quasar_lang::prelude::*;
use quasar_spl::prelude::*;

use crate::errors::RouterError;
use crate::state::{AssetRate, RouterConfig, TreasuryPda};
use crate::token_calls::transfer_checked;

#[derive(Accounts)]
pub struct SwapAssetForUsdcAccountConstraints {
    pub caller: Signer,

    // Owns the USDC treasury and is the mint authority of every asset the
    // router mints; signs the treasury transfer below with its own seeds.
    #[account(seeds(bump = router_config.bump()))]
    pub router_config: Pda<Account<RouterConfig>>,

    pub asset_rate: Account<AssetRate>,

    pub usdc_mint: InterfaceAccount<Mint>,

    #[account(mut)]
    pub asset_mint: InterfaceAccount<Mint>,

    #[account(mut)]
    pub caller_asset_account: InterfaceAccount<TokenAccount>,

    #[account(mut)]
    pub caller_usdc_account: InterfaceAccount<TokenAccount>,

    #[account(mut, seeds())]
    pub router_usdc_treasury: Pda<InterfaceAccount<TokenAccount>, TreasuryPda>,

    pub token_program: Program<Token>,
}

#[inline(always)]
pub fn handle_swap_asset_for_usdc(
    accounts: &mut SwapAssetForUsdcAccountConstraints,
    asset_amount_in: u64,
    minimum_usdc_out: u64,
) -> Result<()> {
    require!(
        accounts.asset_rate.mint() == accounts.asset_mint.address(),
        RouterError::InvalidAssetMint
    );
    require!(
        accounts.usdc_mint.address() == accounts.router_config.usdc_mint(),
        RouterError::WrongUsdcMint
    );

    let rate = accounts.asset_rate.usdc_per_token();
    require!(rate > 0, RouterError::ZeroRate);
    require!(asset_amount_in > 0, RouterError::ZeroAmount);

    // usdc_out = asset_amount_in * rate / 10^asset_decimals  (u128 intermediate,
    // caller gets the floor)
    let one_token = 10u128
        .checked_pow(accounts.asset_mint.decimals() as u32)
        .ok_or(RouterError::MathOverflow)?;
    let usdc_out: u64 = (asset_amount_in as u128)
        .checked_mul(rate as u128)
        .ok_or(RouterError::MathOverflow)?
        .checked_div(one_token)
        .ok_or(RouterError::MathOverflow)?
        .try_into()
        .map_err(|_| RouterError::MathOverflow)?;
    require!(usdc_out >= minimum_usdc_out, RouterError::SlippageExceeded);

    // Burn the caller's asset tokens (caller signs).
    token::burn(
        &accounts.token_program,
        &mut accounts.caller_asset_account,
        &mut accounts.asset_mint,
        &accounts.caller,
        asset_amount_in,
    )
    .invoke()?;

    // Pay USDC from the treasury to the caller; the router config account owns
    // the treasury and signs.
    let seeds = RouterConfig::seeds().with_bump(accounts.router_config.bump());
    let decimals = accounts.usdc_mint.decimals();
    transfer_checked(
        &accounts.token_program,
        &mut accounts.router_usdc_treasury,
        &accounts.usdc_mint,
        &mut accounts.caller_usdc_account,
        &accounts.router_config,
        usdc_out,
        decimals,
    )
    .invoke_signed(&seeds)?;

    Ok(())
}
