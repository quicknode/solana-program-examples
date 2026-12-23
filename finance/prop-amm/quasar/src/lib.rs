#![no_std]

//! Quasar port of the prop-amm example. The design, math, and behavior match
//! the Anchor sibling at `finance/prop-amm/anchor`; see its README for the
//! full walkthrough. This file wires up the program; the per-instruction logic
//! lives in `instructions/`.

use quasar_lang::prelude::*;

mod constants;
pub mod instructions;
pub mod state;
mod token_calls;

use instructions::{
    CloseMarket, DepositInventory, InitializeMarket, SetQuote, Swap, WithdrawInventory,
};

declare_id!("FPTx81bSwghfrwzaQpgmKPw1TnajK66wif1cQyev4GdD");

/// Base-token vault PDA at seeds = [b"base_vault", market].
#[derive(Seeds)]
#[seeds(b"base_vault", market: Address)]
pub struct BaseVaultPda;

/// Quote-token vault PDA at seeds = [b"quote_vault", market].
#[derive(Seeds)]
#[seeds(b"quote_vault", market: Address)]
pub struct QuoteVaultPda;

/// The `initialize_market` instruction's data.
#[derive(InstructionData)]
pub struct InitializeMarketArgs {
    /// A number the creator picks. It is a seed of the market's address, so
    /// the same creator can open another market for the same pair with a
    /// different number.
    pub market_id: u64,
    pub oracle_scale: u32,
    pub spread_bps: u16,
    pub max_confidence_bps: u16,
}

/// The `deposit_inventory` and `withdraw_inventory` instruction's data: how
/// many minor units of each token move.
#[derive(InstructionData)]
pub struct InventoryArgs {
    pub base_amount: u64,
    pub quote_amount: u64,
}

/// The `set_quote` instruction's data.
#[derive(InstructionData)]
pub struct SetQuoteArgs {
    pub spread_bps: u16,
    pub paused: u8,
}

/// The `swap` instruction's data. `direction` is `DIRECTION_BUY_BASE` (0) or
/// `DIRECTION_SELL_BASE` (1).
#[derive(InstructionData)]
pub struct SwapArgs {
    pub direction: u8,
    pub amount_in: u64,
    pub minimum_amount_out: u64,
}

#[program]
mod quasar_prop_amm {
    use super::*;

    /// Anyone may create a market and becomes its operator. The market's
    /// address includes the creator's address and `market_id`.
    #[instruction(0)]
    pub fn initialize_market(mut ctx: Ctx<InitializeMarket, InitializeMarketArgs>) -> Result<()> {
        let InitializeMarketArgs {
            market_id,
            oracle_scale,
            spread_bps,
            max_confidence_bps,
        } = ctx.data;
        instructions::handle_initialize_market(
            &mut ctx.accounts,
            market_id,
            oracle_scale,
            spread_bps,
            max_confidence_bps,
        )
    }

    #[instruction(1)]
    pub fn deposit_inventory(mut ctx: Ctx<DepositInventory, InventoryArgs>) -> Result<()> {
        let InventoryArgs {
            base_amount,
            quote_amount,
        } = ctx.data;
        instructions::handle_deposit_inventory(&mut ctx.accounts, base_amount, quote_amount)
    }

    #[instruction(2)]
    pub fn withdraw_inventory(mut ctx: Ctx<WithdrawInventory, InventoryArgs>) -> Result<()> {
        let InventoryArgs {
            base_amount,
            quote_amount,
        } = ctx.data;
        instructions::handle_withdraw_inventory(&mut ctx.accounts, base_amount, quote_amount)
    }

    #[instruction(3)]
    pub fn set_quote(mut ctx: Ctx<SetQuote, SetQuoteArgs>) -> Result<()> {
        let SetQuoteArgs { spread_bps, paused } = ctx.data;
        instructions::handle_set_quote(&mut ctx.accounts, spread_bps, paused)
    }

    #[instruction(4)]
    pub fn swap(mut ctx: Ctx<Swap, SwapArgs>) -> Result<()> {
        let SwapArgs {
            direction,
            amount_in,
            minimum_amount_out,
        } = ctx.data;
        instructions::handle_swap(&mut ctx.accounts, direction, amount_in, minimum_amount_out)
    }

    /// Operator closes the market and both vaults, recovering all three
    /// rents. Refused while either vault holds tokens. Takes the accounts by
    /// value: closing a vault consumes its wrapper.
    #[instruction(5)]
    pub fn close_market(ctx: Ctx<CloseMarket>) -> Result<()> {
        instructions::handle_close_market(ctx.accounts)
    }
}
