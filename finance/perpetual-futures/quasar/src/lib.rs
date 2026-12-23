#![no_std]

//! Quasar port of the perpetual-futures example. The design, math, and
//! behaviour match the Anchor sibling at `finance/perpetual-futures/anchor`; see
//! its README for the full walkthrough. This file wires up the program; the
//! per-instruction logic lives in `instructions/`.

use quasar_lang::prelude::*;

pub mod constants;
pub mod instructions;
pub mod state;
mod token_calls;

use instructions::{
    AddLiquidity, ClosePosition, CollectFees, InitializePool, LiquidatePosition, OpenPosition,
    RemoveLiquidity, UpdatePriceAverage,
};

declare_id!("GaxH8967GVLxtst2SHCtXxqKQqGxgHyxqYvr9WGe1fmC");

/// Liquidity-provider mint PDA at seeds = [b"lp_mint", pool].
#[derive(Seeds)]
#[seeds(b"lp_mint", pool: Address)]
pub struct LpMintPda;

/// Collateral custody vault PDA at seeds = [b"vault", pool].
#[derive(Seeds)]
#[seeds(b"vault", pool: Address)]
pub struct VaultPda;

/// The `initialize_pool` instruction's data. `pool_id` is the number the
/// creator chooses for the pool; it is one of the seeds of the pool's address.
/// See `state::Pool` for what each other parameter means.
#[derive(InstructionData)]
pub struct InitializePoolArgs {
    pub pool_id: u64,
    pub oracle_scale: u32,
    pub funding_rate_per_second: u64,
    pub open_fee_bps: u16,
    pub close_fee_bps: u16,
    pub initial_margin_bps: u16,
    pub maintenance_margin_bps: u16,
    pub liquidation_fee_bps: u16,
    pub max_confidence_bps: u16,
    pub max_price_deviation_bps: u16,
    pub insurance_fee_bps: u16,
    pub profit_warmup_slots: u64,
}

/// The `add_liquidity` instruction's data.
#[derive(InstructionData)]
pub struct AddLiquidityArgs {
    pub amount: u64,
    pub minimum_shares_out: u64,
}

/// The `remove_liquidity` instruction's data.
#[derive(InstructionData)]
pub struct RemoveLiquidityArgs {
    pub shares: u64,
    pub minimum_amount_out: u64,
}

/// The `open_position` instruction's data. `side` is `SIDE_LONG` (0) or
/// `SIDE_SHORT` (1).
#[derive(InstructionData)]
pub struct OpenPositionArgs {
    pub side: u8,
    pub collateral_amount: u64,
    pub size: u64,
    pub acceptable_price: u64,
}

/// The `close_position` instruction's data.
#[derive(InstructionData)]
pub struct ClosePositionArgs {
    pub minimum_payout: u64,
}

#[program]
mod quasar_perpetual_futures {
    use super::*;

    /// Create a pool for one collateral token, priced by one oracle feed.
    /// Anyone can call it. The caller becomes the pool's authority, and the
    /// pool's address comes from the token, the feed, the caller and the
    /// `pool_id` the caller chooses.
    #[instruction(0)]
    pub fn initialize_pool(mut ctx: Ctx<InitializePool, InitializePoolArgs>) -> Result<()> {
        let InitializePoolArgs {
            pool_id,
            oracle_scale,
            funding_rate_per_second,
            open_fee_bps,
            close_fee_bps,
            initial_margin_bps,
            maintenance_margin_bps,
            liquidation_fee_bps,
            max_confidence_bps,
            max_price_deviation_bps,
            insurance_fee_bps,
            profit_warmup_slots,
        } = ctx.data;
        instructions::handle_initialize_pool(
            &mut ctx.accounts,
            pool_id,
            oracle_scale,
            funding_rate_per_second,
            open_fee_bps,
            close_fee_bps,
            initial_margin_bps,
            maintenance_margin_bps,
            liquidation_fee_bps,
            max_confidence_bps,
            max_price_deviation_bps,
            insurance_fee_bps,
            profit_warmup_slots,
        )
    }

    #[instruction(1)]
    pub fn add_liquidity(mut ctx: Ctx<AddLiquidity, AddLiquidityArgs>) -> Result<()> {
        let AddLiquidityArgs {
            amount,
            minimum_shares_out,
        } = ctx.data;
        instructions::handle_add_liquidity(&mut ctx.accounts, amount, minimum_shares_out)
    }

    #[instruction(2)]
    pub fn remove_liquidity(mut ctx: Ctx<RemoveLiquidity, RemoveLiquidityArgs>) -> Result<()> {
        let RemoveLiquidityArgs {
            shares,
            minimum_amount_out,
        } = ctx.data;
        instructions::handle_remove_liquidity(&mut ctx.accounts, shares, minimum_amount_out)
    }

    #[instruction(3)]
    pub fn open_position(mut ctx: Ctx<OpenPosition, OpenPositionArgs>) -> Result<()> {
        let OpenPositionArgs {
            side,
            collateral_amount,
            size,
            acceptable_price,
        } = ctx.data;
        instructions::handle_open_position(
            &mut ctx.accounts,
            side,
            collateral_amount,
            size,
            acceptable_price,
        )
    }

    #[instruction(4)]
    pub fn close_position(mut ctx: Ctx<ClosePosition, ClosePositionArgs>) -> Result<()> {
        let ClosePositionArgs { minimum_payout } = ctx.data;
        instructions::handle_close_position(&mut ctx.accounts, minimum_payout)
    }

    #[instruction(5)]
    pub fn liquidate_position(mut ctx: Ctx<LiquidatePosition>) -> Result<()> {
        instructions::handle_liquidate_position(&mut ctx.accounts)
    }

    #[instruction(6)]
    pub fn collect_fees(mut ctx: Ctx<CollectFees>) -> Result<()> {
        instructions::handle_collect_fees(&mut ctx.accounts)
    }

    /// Read the oracle, credit the seconds since the previous read to the
    /// price that read saw, record the current price for the next read, and
    /// accrue funding up to now. Permissionless: after a genuine price move
    /// takes the oracle outside the pool's band, anyone can call this
    /// repeatedly as time passes to walk the average toward the new price until
    /// trading resumes.
    #[instruction(7)]
    pub fn update_price_average(mut ctx: Ctx<UpdatePriceAverage>) -> Result<()> {
        instructions::handle_update_price_average(&mut ctx.accounts)
    }
}
