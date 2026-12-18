#![no_std]
// Quasar's `#[account]` / `#[derive(Accounts)]` macros drive account validation
// and CPIs from struct fields that handler code never reads directly, which
// rustc flags as dead code. The shipped Quasar examples allow it crate-wide.
#![allow(dead_code)]

//! A Kamino/Solend-style borrow/lend program, ported to Quasar.
//!
//! Quasar accounts are fixed-size and zero-copy, so this port models an isolated
//! single-collateral, single-borrow position per obligation (mirroring how the
//! shipped Quasar `escrow`/`vault` examples use fixed-size accounts), and accrues
//! interest inline rather than via a separate `refresh` instruction. It keeps
//! every core lending technique: share-token deposits, a kinked-curve interest
//! index, oracle-priced health, and close-factor liquidation with a bonus.

use quasar_lang::prelude::*;

pub mod constants;
pub mod error;
pub mod instructions;
mod last_restart;
mod logic;
pub mod math;
pub mod state;
mod token_calls;

use instructions::*;

declare_id!("RDZr26xXfPx8wqQfxcvJLWccp5ep7jQpnxcbCWPiPQq");

/// `initialize_lending_market`'s parameter.
#[derive(InstructionData)]
pub struct InitializeLendingMarketArgs {
    pub market_id: u64,
}

/// `initialize_reserve`'s parameters, in wire order.
#[derive(InstructionData)]
pub struct InitializeReserveArgs {
    pub loan_to_value_bps: u16,
    pub liquidation_threshold_bps: u16,
    pub liquidation_bonus_bps: u16,
    pub close_factor_bps: u16,
    pub reserve_factor_bps: u16,
    pub optimal_utilization_bps: u16,
    pub min_borrow_rate_bps: u16,
    pub optimal_borrow_rate_bps: u16,
    pub max_borrow_rate_bps: u16,
    pub max_confidence_bps: u16,
}

/// `set_price`'s parameters, in wire order.
#[derive(InstructionData)]
pub struct SetPriceArgs {
    pub price_mantissa: i128,
    pub exponent: i32,
    pub confidence: u64,
}

/// The token amount of `deposit_reserve_liquidity`,
/// `borrow_obligation_liquidity`, `repay_obligation_liquidity` and
/// `liquidate_obligation`.
#[derive(InstructionData)]
pub struct AmountArgs {
    pub amount: u64,
}

/// The share count of `redeem_reserve_collateral`,
/// `deposit_obligation_collateral` and `withdraw_obligation_collateral`.
#[derive(InstructionData)]
pub struct SharesArgs {
    pub shares: u64,
}

#[program]
mod quasar_lending {
    use super::*;

    #[instruction(0)]
    pub fn initialize_lending_market(
        mut ctx: Ctx<InitializeLendingMarket, InitializeLendingMarketArgs>,
    ) -> Result<()> {
        let market_id = ctx.data.market_id;
        ctx.accounts.run(market_id)
    }

    #[instruction(1)]
    pub fn initialize_reserve(
        mut ctx: Ctx<InitializeReserve, InitializeReserveArgs>,
    ) -> Result<()> {
        let InitializeReserveArgs {
            loan_to_value_bps,
            liquidation_threshold_bps,
            liquidation_bonus_bps,
            close_factor_bps,
            reserve_factor_bps,
            optimal_utilization_bps,
            min_borrow_rate_bps,
            optimal_borrow_rate_bps,
            max_borrow_rate_bps,
            max_confidence_bps,
        } = ctx.data;
        ctx.accounts.run(
            loan_to_value_bps,
            liquidation_threshold_bps,
            liquidation_bonus_bps,
            close_factor_bps,
            reserve_factor_bps,
            optimal_utilization_bps,
            min_borrow_rate_bps,
            optimal_borrow_rate_bps,
            max_borrow_rate_bps,
            max_confidence_bps,
        )
    }

    #[instruction(2)]
    pub fn set_price(mut ctx: Ctx<SetPrice, SetPriceArgs>) -> Result<()> {
        let SetPriceArgs {
            price_mantissa,
            exponent,
            confidence,
        } = ctx.data;
        ctx.accounts.run(price_mantissa, exponent, confidence)
    }

    #[instruction(3)]
    pub fn deposit_reserve_liquidity(
        mut ctx: Ctx<DepositReserveLiquidity, AmountArgs>,
    ) -> Result<()> {
        let amount = ctx.data.amount;
        ctx.accounts.run(amount)
    }

    #[instruction(4)]
    pub fn redeem_reserve_collateral(
        mut ctx: Ctx<RedeemReserveCollateral, SharesArgs>,
    ) -> Result<()> {
        let shares = ctx.data.shares;
        ctx.accounts.run(shares)
    }

    #[instruction(5)]
    pub fn initialize_obligation(mut ctx: Ctx<InitializeObligation>) -> Result<()> {
        ctx.accounts.run()
    }

    #[instruction(6)]
    pub fn deposit_obligation_collateral(
        mut ctx: Ctx<DepositObligationCollateral, SharesArgs>,
    ) -> Result<()> {
        let shares = ctx.data.shares;
        ctx.accounts.run(shares)
    }

    #[instruction(7)]
    pub fn withdraw_obligation_collateral(
        ctx: Ctx<WithdrawObligationCollateral, SharesArgs>,
    ) -> Result<()> {
        let shares = ctx.data.shares;
        ctx.accounts.run(shares)
    }

    #[instruction(8)]
    pub fn borrow_obligation_liquidity(
        mut ctx: Ctx<BorrowObligationLiquidity, AmountArgs>,
    ) -> Result<()> {
        let amount = ctx.data.amount;
        ctx.accounts.run(amount)
    }

    #[instruction(9)]
    pub fn repay_obligation_liquidity(
        mut ctx: Ctx<RepayObligationLiquidity, AmountArgs>,
    ) -> Result<()> {
        let amount = ctx.data.amount;
        ctx.accounts.run(amount)
    }

    #[instruction(10)]
    pub fn liquidate_obligation(ctx: Ctx<LiquidateObligation, AmountArgs>) -> Result<()> {
        let amount = ctx.data.amount;
        ctx.accounts.run(amount)
    }

    #[instruction(11)]
    pub fn collect_program_fees(mut ctx: Ctx<CollectProgramFees>) -> Result<()> {
        ctx.accounts.run()
    }

    #[instruction(12)]
    pub fn close_obligation(mut ctx: Ctx<CloseObligation>) -> Result<()> {
        ctx.accounts.run()
    }
}
