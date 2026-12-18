use quasar_lang::{prelude::*, system, sysvar::RentSource, wrapper::ProgramId};
use quasar_spl::prelude::*;

use crate::errors::FundError;
use crate::state::{ApprovedAsset, AssetConfig, AssetVaultPda, Fund, MAX_ASSETS, Registry};
use crate::token_calls::{TOKEN_ACCOUNT_LEN, initialize_account3};

#[derive(Accounts)]
pub struct AddAssetAccountConstraints {
    #[account(mut)]
    pub manager: Signer,

    #[account(
        mut,
        seeds(fund.index(), bump = fund.bump()),
        has_one(manager),
        has_one(registry @ FundError::InvalidRegistry),
    )]
    pub fund: Pda<Account<Fund>>,

    pub registry: Account<Registry>,

    // Mints are `InterfaceAccount`s: Quasar 0.2.0's IDL build cannot describe
    // the classic layout's `COption` fields.
    pub asset_mint: InterfaceAccount<Mint>,

    /// Proof the mint is approved and the source of its official price feed.
    #[account(seeds(registry, asset_mint, bump = approved_asset.bump()))]
    pub approved_asset: Pda<Account<ApprovedAsset>>,

    #[account(init(payer = manager), seeds(fund, fund.asset_count()))]
    pub asset_config: Pda<Account<AssetConfig>>,

    /// Fund-owned vault for this asset. Quasar 0.2.0's `init(..), token(..)`
    /// takes no `seeds`, so `seeds(..)` only checks the address here, and the
    /// handler creates and initializes the vault with hand-built calls.
    #[account(mut, seeds(fund, fund.asset_count()))]
    pub vault_asset: Pda<UncheckedAccount, AssetVaultPda>,

    pub rent: Sysvar<Rent>,
    pub token_program: Program<Token>,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
pub fn handle_add_asset(accounts: &mut AddAssetAccountConstraints, weight_bps: u16) -> Result<()> {
    require!(
        accounts.fund.asset_count() < MAX_ASSETS,
        FundError::TooManyAssets
    );

    let total_weight = accounts.fund.total_weight_bps();
    let new_total = (total_weight as u32)
        .checked_add(weight_bps as u32)
        .ok_or(FundError::MathOverflow)?;
    require!(new_total <= 10_000, FundError::WeightOverflow);

    let index = accounts.fund.asset_count();
    let fund = *accounts.fund.address();

    let vault_signer = AssetVaultPda::seeds(&fund, &index).with_bump(accounts.vault_asset.bump());
    system::create(
        &accounts.system_program,
        &accounts.manager,
        &mut accounts.vault_asset,
        TOKEN_ACCOUNT_LEN,
        &Token::ID,
        Some(&vault_signer),
        &RentSource::new(Some(accounts.rent.entry())),
    )?;
    initialize_account3(
        &accounts.token_program,
        &mut accounts.vault_asset,
        &accounts.asset_mint,
        &fund,
    )
    .invoke()?;

    let bump = accounts.asset_config.bump();
    accounts.asset_config.set_inner(&AssetConfig {
        fund,
        index,
        mint: *accounts.asset_mint.address(),
        decimals: accounts.asset_mint.decimals(),
        // Copied from the registry entry, never supplied by the manager.
        price_feed: *accounts.approved_asset.price_feed(),
        vault: *accounts.vault_asset.address(),
        weight_bps,
        bump,
    })?;

    accounts
        .fund
        .set_asset_count(index.checked_add(1).ok_or(FundError::MathOverflow)?)?;
    accounts.fund.set_total_weight_bps(new_total as u16)?;
    Ok(())
}
