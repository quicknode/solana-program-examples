use quasar_lang::prelude::*;
use quasar_spl::prelude::*;

use crate::state::{ApprovedAsset, Registry};

#[derive(Accounts)]
pub struct ApproveAssetAccountConstraints {
    #[account(mut)]
    pub authority: Signer,

    #[account(seeds(authority, bump = registry.bump()), has_one(authority))]
    pub registry: Pda<Account<Registry>>,

    // Mints are `InterfaceAccount`s: Quasar 0.2.0's IDL build cannot describe
    // the classic layout's `COption` fields.
    pub asset_mint: InterfaceAccount<Mint>,

    #[account(init(payer = authority), seeds(registry, asset_mint))]
    pub approved_asset: Pda<Account<ApprovedAsset>>,

    pub rent: Sysvar<Rent>,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
pub fn handle_approve_asset(
    accounts: &mut ApproveAssetAccountConstraints,
    price_feed: Address,
) -> Result<()> {
    let bump = accounts.approved_asset.bump();
    accounts.approved_asset.set_inner(&ApprovedAsset {
        registry: *accounts.registry.address(),
        mint: *accounts.asset_mint.address(),
        price_feed,
        bump,
    })
}
