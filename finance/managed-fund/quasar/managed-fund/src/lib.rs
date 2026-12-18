#![no_std]

use quasar_lang::prelude::*;

mod basket;
pub mod errors;
pub mod instructions;
pub mod last_restart;
pub mod oracle;
mod router;
pub mod state;
mod token_calls;

pub use instructions::{
    AddAssetAccountConstraints, ApproveAssetAccountConstraints, CollectFeesAccountConstraints,
    DepositAccountConstraints, InitializeFundAccountConstraints,
    InitializeRegistryAccountConstraints, RebalanceAccountConstraints, SetWeightAccountConstraints,
    WithdrawAccountConstraints,
};

declare_id!("VLT5W7bqhRN4nCdRpXm8UfHRxZd9EuZGqiSAkGHQfGh");

/// `approve_asset`'s parameter.
#[derive(InstructionData)]
pub struct ApproveAssetArgs {
    pub price_feed: Address,
}

/// `initialize_fund`'s parameters, in wire order.
#[derive(InstructionData)]
pub struct InitializeFundArgs {
    pub index: u64,
    pub fee_bps: u16,
    pub max_slippage_bps: u16,
    pub rebalance_threshold_bps: u16,
    pub swap_router: Address,
}

/// `add_asset`'s and `set_weight`'s parameter.
#[derive(InstructionData)]
pub struct WeightArgs {
    pub weight_bps: u16,
}

/// `deposit`'s parameters, in wire order.
#[derive(InstructionData)]
pub struct DepositArgs {
    pub usdc_amount: u64,
    pub minimum_shares: u64,
}

/// `withdraw`'s parameters, in wire order.
#[derive(InstructionData)]
pub struct WithdrawArgs {
    pub shares_to_burn: u64,
    pub min_usdc_out: u64,
}

/// `rebalance`'s parameters, in wire order.
#[derive(InstructionData)]
pub struct RebalanceArgs {
    pub sell_index: u8,
    pub buy_index: u8,
}

/// Tokenized multi-asset managed fund. A manager assembles a basket of
/// curator-approved assets at target weights; depositors receive shares priced at
/// net asset value, and each deposit is immediately deployed into the basket by
/// swapping USDC through a registered router. Withdrawals redeem shares for a
/// proportional slice of every vault. See README.md for the full walkthrough.
#[program]
mod quasar_managed_fund {
    use super::*;

    /// Create a curated approved_asset of assets, owned by `authority` (not a
    /// manager).
    #[instruction(0)]
    pub fn initialize_registry(mut ctx: Ctx<InitializeRegistryAccountConstraints>) -> Result<()> {
        instructions::initialize_registry::handle_initialize_registry(&mut ctx.accounts)
    }

    /// Approve a mint and bind it to its official price feed. Registry authority
    /// only.
    #[instruction(1)]
    pub fn approve_asset(
        mut ctx: Ctx<ApproveAssetAccountConstraints, ApproveAssetArgs>,
    ) -> Result<()> {
        let price_feed = ctx.data.price_feed;
        instructions::approve_asset::handle_approve_asset(&mut ctx.accounts, price_feed)
    }

    /// Open a fund at a caller-chosen index. Manager pays and becomes the
    /// fund's manager.
    #[instruction(2)]
    pub fn initialize_fund(
        mut ctx: Ctx<InitializeFundAccountConstraints, InitializeFundArgs>,
    ) -> Result<()> {
        let args = &ctx.data;
        let (index, fee_bps, max_slippage_bps, rebalance_threshold_bps, swap_router) = (
            args.index,
            args.fee_bps,
            args.max_slippage_bps,
            args.rebalance_threshold_bps,
            args.swap_router,
        );
        instructions::initialize_fund::handle_initialize_fund(
            &mut ctx.accounts,
            index,
            fee_bps,
            max_slippage_bps,
            rebalance_threshold_bps,
            swap_router,
        )
    }

    /// Add a curator-approved asset to the fund at the next index. Manager only.
    #[instruction(3)]
    pub fn add_asset(mut ctx: Ctx<AddAssetAccountConstraints, WeightArgs>) -> Result<()> {
        let weight_bps = ctx.data.weight_bps;
        instructions::add_asset::handle_add_asset(&mut ctx.accounts, weight_bps)
    }

    /// Change an asset's target weight, or set it to zero to retire it. Manager
    /// only.
    #[instruction(4)]
    pub fn set_weight(mut ctx: Ctx<SetWeightAccountConstraints, WeightArgs>) -> Result<()> {
        let weight_bps = ctx.data.weight_bps;
        instructions::set_weight::handle_set_weight(&mut ctx.accounts, weight_bps)
    }

    /// Deposit USDC, receive shares priced at net asset value, and immediately
    /// deploy the deposit into the basket at its target weights.
    #[instruction(5)]
    pub fn deposit(mut ctx: Ctx<DepositAccountConstraints, DepositArgs>) -> Result<()> {
        let (usdc_amount, minimum_shares) = (ctx.data.usdc_amount, ctx.data.minimum_shares);
        instructions::deposit::handle_deposit(&mut ctx.accounts, usdc_amount, minimum_shares)
    }

    /// Accrue the time-based management fee, minting fresh shares to the manager.
    #[instruction(6)]
    pub fn collect_fees(mut ctx: Ctx<CollectFeesAccountConstraints>) -> Result<()> {
        instructions::collect_fees::handle_collect_fees(&mut ctx.accounts)
    }

    /// Burn shares and redeem a proportional slice of the USDC vault and every
    /// asset vault, paid in kind.
    #[instruction(7)]
    pub fn withdraw(mut ctx: Ctx<WithdrawAccountConstraints, WithdrawArgs>) -> Result<()> {
        let (shares_to_burn, min_usdc_out) = (ctx.data.shares_to_burn, ctx.data.min_usdc_out);
        instructions::withdraw::handle_withdraw(&mut ctx.accounts, shares_to_burn, min_usdc_out)
    }

    /// Sell an asset that has drifted above its target weight and buy one below
    /// its target. Anyone may call it: the program computes the trade, so the
    /// caller chooses only which pair to restore.
    #[instruction(8)]
    pub fn rebalance(mut ctx: Ctx<RebalanceAccountConstraints, RebalanceArgs>) -> Result<()> {
        let (sell_index, buy_index) = (ctx.data.sell_index, ctx.data.buy_index);
        instructions::rebalance::handle_rebalance(&mut ctx.accounts, sell_index, buy_index)
    }
}
