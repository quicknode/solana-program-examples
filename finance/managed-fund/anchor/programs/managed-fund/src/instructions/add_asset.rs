use anchor_lang::prelude::*;
use anchor_spl::{
    associated_token::AssociatedToken,
    token_interface::{Mint, TokenAccount, TokenInterface},
};

use crate::error::FundError;
use crate::state::{ApprovedAsset, AssetConfig, Fund, Registry, MAX_ASSETS};

#[derive(Accounts)]
pub struct AddAssetAccountConstraints {
    #[account(mut, address = fund.manager)]
    pub manager: Signer,

    #[account(
        mut,
        seeds = [b"fund", fund.index.to_le_bytes()],
        bump = fund.bump,
    )]
    pub fund: BorshAccount<Fund>,

    #[account(address = fund.registry @ FundError::InvalidRegistry)]
    pub registry: BorshAccount<Registry>,

    /// The fund's USDC mint, read only for the token program that owns it.
    /// `deposit` and `rebalance` move USDC, the shares and every asset with one
    /// token program, so an asset on any other program could never be bought.
    #[account(
        address = fund.usdc_mint @ FundError::InvalidUsdcMint,
        owner = *token_program.address() @ FundError::TokenProgramMismatch
    )]
    pub usdc_mint: InterfaceAccount<Mint>,

    /// Must be owned by `token_program`, and so by USDC's token program, or
    /// creating its vault below fails.
    pub asset_mint: InterfaceAccount<Mint>,

    /// Proof the mint is approved, and the source of its official price feed.
    /// Seeds tie it to this registry and this mint; existence means approved.
    #[account(
        seeds = [b"approved_asset", registry.address().as_ref(), asset_mint.address().as_ref()],
        bump = approved_asset.bump
    )]
    pub approved_asset: BorshAccount<ApprovedAsset>,

    #[account(
        init,
        payer = manager,
        space = AssetConfig::DISCRIMINATOR.len() + AssetConfig::INIT_SPACE,
        seeds = [b"asset", fund.address().as_ref(), &[fund.asset_count]],
        bump
    )]
    pub asset_config: BorshAccount<AssetConfig>,

    /// Fund-owned vault for this asset.
    // `init_if_needed`, not `init`: the vault's address is the fund PDA's
    // associated token account for `asset_mint`, which anyone can create,
    // before or after the fund exists. With `init`, that would stop the
    // manager from ever adding this asset, since this program never closes the
    // vault. Tokens already in it sit outside `asset_holdings`, like any other
    // donation.
    #[account(
        init_if_needed,
        payer = manager,
        associated_token::mint = asset_mint,
        associated_token::authority = fund,
        associated_token::token_program = token_program
    )]
    pub vault_asset: InterfaceAccount<TokenAccount>,

    pub associated_token_program: Program<AssociatedToken>,
    pub token_program: Interface<TokenInterface>,
    pub system_program: Program<System>,
}

pub fn handle_add_asset(
    context: &mut Context<AddAssetAccountConstraints>,
    weight_bps: u16,
) -> Result<()> {
    let fund = &mut context.accounts.fund;

    require!(fund.asset_count < MAX_ASSETS, FundError::TooManyAssets);

    let new_total = (fund.total_weight_bps as u32)
        .checked_add(weight_bps as u32)
        .ok_or(FundError::MathOverflow)?;
    require!(new_total <= 10_000, FundError::WeightOverflow);

    let index = fund.asset_count;

    *context.accounts.asset_config = AssetConfig {
        fund: *fund.address(),
        index,
        mint: *context.accounts.asset_mint.address(),
        decimals: context.accounts.asset_mint.decimals(),
        // Copied from the registry entry, never supplied by the manager.
        price_feed: context.accounts.approved_asset.price_feed,
        vault: *context.accounts.vault_asset.address(),
        weight_bps,
        bump: context.bumps.asset_config,
    };

    fund.asset_count = index.checked_add(1).ok_or(FundError::MathOverflow)?;
    fund.total_weight_bps = new_total as u16;

    Ok(())
}
