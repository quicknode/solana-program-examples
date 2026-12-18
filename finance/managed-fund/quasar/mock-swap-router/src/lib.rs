#![no_std]

use quasar_lang::prelude::*;

pub mod errors;
pub mod instructions;
pub mod state;
mod token_calls;

pub use instructions::{
    InitializeRouterAccountConstraints, SetRateAccountConstraints,
    SwapAssetForUsdcAccountConstraints, SwapUsdcForAssetAccountConstraints,
};

declare_id!("SWPR8Rk3aq3DrDGLdaANq7xCMnXoUFUJWJJmCWxc8Jm");

/// `set_rate`'s parameter.
#[derive(InstructionData)]
pub struct SetRateArgs {
    pub usdc_per_token: u64,
}

/// `swap_usdc_for_asset`'s parameters, in wire order.
#[derive(InstructionData)]
pub struct SwapUsdcForAssetArgs {
    pub usdc_amount_in: u64,
    pub minimum_asset_out: u64,
}

/// `swap_asset_for_usdc`'s parameters, in wire order.
#[derive(InstructionData)]
pub struct SwapAssetForUsdcArgs {
    pub asset_amount_in: u64,
    pub minimum_usdc_out: u64,
}

/// A mock constant-rate swap router used by the managed-fund example. It
/// swaps an approved asset against USDC at an admin-set fixed rate: buying an
/// asset mints it against USDC paid into the treasury; selling burns it and
/// pays USDC out. Stand-in for a real AMM or aggregator so the managed-fund
/// example is self-contained.
#[program]
mod quasar_mock_swap_router {
    use super::*;

    #[instruction(0)]
    pub fn initialize_router(mut ctx: Ctx<InitializeRouterAccountConstraints>) -> Result<()> {
        instructions::initialize_router::handle_initialize_router(&mut ctx.accounts)
    }

    #[instruction(1)]
    pub fn set_rate(mut ctx: Ctx<SetRateAccountConstraints, SetRateArgs>) -> Result<()> {
        let usdc_per_token = ctx.data.usdc_per_token;
        instructions::set_rate::handle_set_rate(&mut ctx.accounts, usdc_per_token)
    }

    #[instruction(2)]
    pub fn swap_usdc_for_asset(
        mut ctx: Ctx<SwapUsdcForAssetAccountConstraints, SwapUsdcForAssetArgs>,
    ) -> Result<()> {
        let (usdc_amount_in, minimum_asset_out) =
            (ctx.data.usdc_amount_in, ctx.data.minimum_asset_out);
        instructions::swap_usdc_for_asset::handle_swap_usdc_for_asset(
            &mut ctx.accounts,
            usdc_amount_in,
            minimum_asset_out,
        )
    }

    #[instruction(3)]
    pub fn swap_asset_for_usdc(
        mut ctx: Ctx<SwapAssetForUsdcAccountConstraints, SwapAssetForUsdcArgs>,
    ) -> Result<()> {
        let (asset_amount_in, minimum_usdc_out) =
            (ctx.data.asset_amount_in, ctx.data.minimum_usdc_out);
        instructions::swap_asset_for_usdc::handle_swap_asset_for_usdc(
            &mut ctx.accounts,
            asset_amount_in,
            minimum_usdc_out,
        )
    }
}
