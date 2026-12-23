#![no_std]

use quasar_lang::prelude::*;

pub mod errors;
pub mod instructions;
pub mod state;
mod token_calls;

pub use instructions::{
    CancelOrderAccountConstraints, CloseMarketUserAccountConstraints, CloseOrderAccountConstraints,
    InitializeMarketAccountConstraints, InitializeMarketUserAccountConstraints,
    PauseMarketAccountConstraints, PlaceOrderAccountConstraints, ResumeMarketAccountConstraints,
    SettleFundsAccountConstraints, WithdrawFeesAccountConstraints,
};

declare_id!("C69UJ8irfmHq5ysyLek7FKApHR86FBeupiz4JnoyPzzx");

/// `initialize_market`'s parameters, in wire order.
#[derive(InstructionData)]
pub struct InitializeMarketArgs {
    pub fee_basis_points: u16,
    pub tick_size: u64,
    pub base_lot_size: u64,
    pub quote_lot_size: u64,
    pub min_order_size: u64,
    pub market_id: u64,
}

/// `place_order`'s parameters, in wire order. `side` is 0 for a bid and 1
/// for an ask.
#[derive(InstructionData)]
pub struct PlaceOrderArgs {
    pub side: u8,
    pub price: u64,
    pub quantity: u64,
    pub order_id: u64,
}

/// Central limit order book (CLOB) for a single (base, quote) token pair. Users
/// post bids or asks at their chosen prices; the program crosses opposing
/// orders in price-time priority, credits fills to maker/taker unsettled
/// balances, routes the taker fee to a fee vault, and rests any unmatched
/// remainder on the book. See README.md for the full walkthrough.
#[program]
mod quasar_order_book {
    use super::*;

    /// Create a market for a (base, quote) pair. Anyone can call this. The
    /// market's address comes from the two tokens, the creator's address and
    /// `market_id`, a number the creator picks, so every creator has their
    /// own addresses for a pair. The Market PDA, the two PDA-authority
    /// vaults, and the fee vault are created here; the client pre-creates
    /// the large order-book account (see `initialize_market`). The creator
    /// becomes the market's authority.
    #[instruction(0)]
    pub fn initialize_market(
        mut ctx: Ctx<InitializeMarketAccountConstraints, InitializeMarketArgs>,
    ) -> Result<()> {
        let args = &ctx.data;
        let (fee_basis_points, tick_size, base_lot_size, quote_lot_size, min_order_size, market_id) = (
            args.fee_basis_points,
            args.tick_size,
            args.base_lot_size,
            args.quote_lot_size,
            args.min_order_size,
            args.market_id,
        );
        instructions::initialize_market::handle_initialize_market(
            &mut ctx.accounts,
            fee_basis_points,
            tick_size,
            base_lot_size,
            quote_lot_size,
            min_order_size,
            market_id,
        )
    }

    /// Create a per-user, per-market account tracking a user's open orders and
    /// unsettled balances.
    #[instruction(1)]
    pub fn initialize_market_user(
        mut ctx: Ctx<InitializeMarketUserAccountConstraints>,
    ) -> Result<()> {
        instructions::initialize_market_user::handle_initialize_market_user(&mut ctx.accounts)
    }

    /// Place a bid or ask (`side`: 0 = Bid, 1 = Ask). Locks the required funds,
    /// crosses the opposing side of the book in price-time priority, credits
    /// fills to maker/taker `unsettled_*` balances, routes the taker fee to the
    /// fee vault, and rests any remainder at the caller's limit price.
    ///
    /// Resting maker orders to cross are supplied as remaining accounts, in
    /// pairs of `(maker_order, maker_market_user)`, in the book's price-time
    /// priority. `order_id` must equal the book's current `next_order_id`.
    #[instruction(2)]
    pub fn place_order(mut ctx: Ctx<PlaceOrderAccountConstraints, PlaceOrderArgs>) -> Result<()> {
        let args = &ctx.data;
        let (side, price, quantity, order_id) =
            (args.side, args.price, args.quantity, args.order_id);
        instructions::place_order::handle_place_order(
            &mut ctx.accounts,
            side,
            price,
            quantity,
            order_id,
        )
    }

    /// Cancel an open (or partially filled) order. Credits the remaining locked
    /// amount back to the owner's unsettled balance; the token transfer happens
    /// on settle_funds.
    #[instruction(3)]
    pub fn cancel_order(mut ctx: Ctx<CancelOrderAccountConstraints>) -> Result<()> {
        instructions::cancel_order::handle_cancel_order(&mut ctx.accounts)
    }

    /// Move accumulated unsettled balances out of the market vaults into the
    /// user's token accounts. No-op if both balances are zero.
    #[instruction(4)]
    pub fn settle_funds(mut ctx: Ctx<SettleFundsAccountConstraints>) -> Result<()> {
        instructions::settle_funds::handle_settle_funds(&mut ctx.accounts)
    }

    /// Drain the fee vault into the market authority's token account.
    /// Authority-gated - only the market's stored `authority` may call this.
    #[instruction(5)]
    pub fn withdraw_fees(mut ctx: Ctx<WithdrawFeesAccountConstraints>) -> Result<()> {
        instructions::withdraw_fees::handle_withdraw_fees(&mut ctx.accounts)
    }

    /// Stop the market taking new orders: `place_order` is refused with
    /// `MarketPaused` until `resume_market`. Cancels, settlements and fee
    /// withdrawals keep working while the market is paused. Only the
    /// market's stored `authority` may call this.
    #[instruction(6)]
    pub fn pause_market(mut ctx: Ctx<PauseMarketAccountConstraints>) -> Result<()> {
        instructions::pause_market::handle_pause_market(&mut ctx.accounts)
    }

    /// Reopen a paused market so `place_order` accepts orders again. Only
    /// the market's stored `authority` may call this.
    #[instruction(7)]
    pub fn resume_market(mut ctx: Ctx<ResumeMarketAccountConstraints>) -> Result<()> {
        instructions::resume_market::handle_resume_market(&mut ctx.accounts)
    }

    /// Close a Filled or Cancelled order's account and return its rent to
    /// the order's owner, who signs. An order still resting on the book
    /// (Open or PartiallyFilled) is refused with `OrderNotClosable`.
    #[instruction(8)]
    pub fn close_order(mut ctx: Ctx<CloseOrderAccountConstraints>) -> Result<()> {
        instructions::close_order::handle_close_order(&mut ctx.accounts)
    }

    /// Close the owner's MarketUser account for this market and return its
    /// rent to them. Refused with `MarketUserNotClosable` while the account
    /// lists an open order or holds an unsettled balance.
    #[instruction(9)]
    pub fn close_market_user(mut ctx: Ctx<CloseMarketUserAccountConstraints>) -> Result<()> {
        instructions::close_market_user::handle_close_market_user(&mut ctx.accounts)
    }
}
