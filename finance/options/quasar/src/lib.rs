#![no_std]

//! Quasar port of the options example. The design, math, and behavior match
//! the Anchor sibling at `finance/options/anchor`; see its README for the
//! full walkthrough. This file wires up the program; the per-instruction
//! logic lives in `instructions/`.

use quasar_lang::prelude::*;

pub mod constants;
pub mod errors;
pub mod instructions;
pub mod state;

use instructions::{
    BuyOptionAccountConstraints, BuyOptionArguments, CancelOptionAccountConstraints,
    CollectFeesAccountConstraints, CollectProceedsAccountConstraints,
    ExerciseOptionAccountConstraints, InitializeMarketAccountConstraints,
    ReclaimCollateralAccountConstraints, WriteOptionAccountConstraints, WriteOptionArguments,
};

declare_id!("2gmMGMmipfYypLxWsvQ5GQJT5AGnMWmk4Rb9vQMRo6ig");

/// The `initialize_market` instruction's data.
#[derive(InstructionData)]
pub struct InitializeMarketArgs {
    pub market_id: u64,
    pub fee_bps: u16,
}

/// The `write_option` instruction's data.
#[derive(InstructionData)]
pub struct WriteOptionArgs {
    pub id: u64,
    pub kind: u8,
    pub underlying_amount: u64,
    pub strike_amount: u64,
    pub premium: u64,
    pub expiry: i64,
}

/// The `buy_option` instruction's data: the five terms the buyer saw.
#[derive(InstructionData)]
pub struct BuyOptionArgs {
    pub kind: u8,
    pub underlying_amount: u64,
    pub strike_amount: u64,
    pub premium: u64,
    pub expiry: i64,
}

#[program]
mod quasar_options {
    use super::*;

    #[instruction(0)]
    pub fn initialize_market(
        mut ctx: Ctx<InitializeMarketAccountConstraints, InitializeMarketArgs>,
    ) -> Result<()> {
        let InitializeMarketArgs { market_id, fee_bps } = ctx.data;
        instructions::handle_initialize_market(&mut ctx.accounts, market_id, fee_bps)
    }

    #[instruction(1)]
    pub fn write_option(
        mut ctx: Ctx<WriteOptionAccountConstraints, WriteOptionArgs>,
    ) -> Result<()> {
        let WriteOptionArgs {
            id,
            kind,
            underlying_amount,
            strike_amount,
            premium,
            expiry,
        } = ctx.data;
        instructions::handle_write_option(
            &mut ctx.accounts,
            WriteOptionArguments {
                id,
                kind,
                underlying_amount,
                strike_amount,
                premium,
                expiry,
            },
        )
    }

    /// The five terms are the ones the buyer saw; the purchase is refused
    /// unless the option still has exactly those terms.
    #[instruction(2)]
    pub fn buy_option(mut ctx: Ctx<BuyOptionAccountConstraints, BuyOptionArgs>) -> Result<()> {
        let BuyOptionArgs {
            kind,
            underlying_amount,
            strike_amount,
            premium,
            expiry,
        } = ctx.data;
        instructions::handle_buy_option(
            &mut ctx.accounts,
            BuyOptionArguments {
                kind,
                underlying_amount,
                strike_amount,
                premium,
                expiry,
            },
        )
    }

    #[instruction(3)]
    pub fn cancel_option(mut ctx: Ctx<CancelOptionAccountConstraints>) -> Result<()> {
        instructions::handle_cancel_option(&mut ctx.accounts)
    }

    #[instruction(4)]
    pub fn exercise_option(mut ctx: Ctx<ExerciseOptionAccountConstraints>) -> Result<()> {
        instructions::handle_exercise_option(&mut ctx.accounts)
    }

    #[instruction(5)]
    pub fn collect_proceeds(mut ctx: Ctx<CollectProceedsAccountConstraints>) -> Result<()> {
        instructions::handle_collect_proceeds(&mut ctx.accounts)
    }

    #[instruction(6)]
    pub fn reclaim_collateral(mut ctx: Ctx<ReclaimCollateralAccountConstraints>) -> Result<()> {
        instructions::handle_reclaim_collateral(&mut ctx.accounts)
    }

    #[instruction(7)]
    pub fn collect_fees(mut ctx: Ctx<CollectFeesAccountConstraints>) -> Result<()> {
        instructions::handle_collect_fees(&mut ctx.accounts)
    }
}
