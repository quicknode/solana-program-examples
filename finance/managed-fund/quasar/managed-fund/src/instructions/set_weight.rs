use quasar_lang::prelude::*;

use crate::errors::FundError;
use crate::state::{AssetConfig, Fund};

#[derive(Accounts)]
pub struct SetWeightAccountConstraints {
    pub manager: Signer,

    #[account(mut, seeds(fund.index(), bump = fund.bump()), has_one(manager))]
    pub fund: Pda<Account<Fund>>,

    #[account(
        mut,
        seeds(fund, asset_config.index(), bump = asset_config.bump()),
    )]
    pub asset_config: Pda<Account<AssetConfig>>,
}

/// Change an asset's target weight. Setting it to zero retires the asset:
/// deposits stop allocating to it and `rebalance` may sell all of its holdings
/// whatever the fund's threshold, leaving an empty vault at the asset's index.
/// The index is never reused, so the contiguous `0..asset_count` range the
/// valuation handlers depend on stays intact. Funds do not move here.
#[inline(always)]
pub fn handle_set_weight(
    accounts: &mut SetWeightAccountConstraints,
    weight_bps: u16,
) -> Result<()> {
    let total_weight = accounts.fund.total_weight_bps();
    let old_weight = accounts.asset_config.weight_bps();

    let new_total = total_weight
        .checked_sub(old_weight)
        .ok_or(FundError::MathOverflow)?
        .checked_add(weight_bps)
        .ok_or(FundError::MathOverflow)?;
    require!(new_total <= 10_000, FundError::WeightOverflow);

    accounts.asset_config.set_weight_bps(weight_bps)?;
    accounts.fund.set_total_weight_bps(new_total)?;
    Ok(())
}
