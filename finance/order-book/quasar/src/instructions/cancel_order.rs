use quasar_lang::prelude::*;

use crate::errors::OrderBookError;
use crate::state::{
    Market, MarketUser, Order, OrderSide, OrderStatus, credit_unfilled_lock, load_order_book_mut,
    read_stored, remove_open_order,
};

#[derive(Accounts)]
pub struct CancelOrderAccountConstraints {
    #[account(has_one(order_book @ OrderBookError::InvalidOrderBook))]
    pub market: Account<Market>,

    // Not a PDA (see initialize_market); bound to `market` via has_one.
    #[account(mut)]
    pub order_book: UncheckedAccount,

    #[account(mut, seeds(market, order.order_id(), bump = order.bump()))]
    pub order: Pda<Account<Order>>,

    #[account(mut, seeds(market, owner, bump = market_user.bump()))]
    pub market_user: Pda<Account<MarketUser>>,

    pub owner: Signer,
}

#[inline(always)]
pub fn handle_cancel_order(accounts: &mut CancelOrderAccountConstraints) -> Result<()> {
    let mut order: Order = read_stored(&*accounts.order)?;

    require!(
        order.owner == *accounts.owner.address(),
        OrderBookError::Unauthorized
    );

    require!(
        order.status == OrderStatus::Open as u8
            || order.status == OrderStatus::PartiallyFilled as u8,
        OrderBookError::OrderNotCancellable
    );

    let side = OrderSide::from_u8(order.side).ok_or(OrderBookError::OrderNotCancellable)?;

    // Funds the order had locked in the vault are now owed back to the owner.
    // Credit the appropriate unsettled balance; settle_funds moves those funds
    // from the vault to the owner's token account.
    let mut market_user: MarketUser = read_stored(&*accounts.market_user)?;
    credit_unfilled_lock(
        &order,
        accounts.market.base_lot_size(),
        accounts.market.quote_lot_size(),
        &mut market_user,
    )?;
    remove_open_order(
        &mut market_user.open_orders,
        &mut market_user.open_orders_len,
        order.order_id,
    );
    accounts.market_user.set_inner(&market_user)?;

    // Remove the leaf from the slab. The side comes from the Order account, so
    // no cross-side scan is needed.
    let order_book = load_order_book_mut(accounts.order_book.data_mut())?;
    let removed = order_book.remove_from(side, order.order_id);
    require!(removed, OrderBookError::OrderNotFound);

    order.status = OrderStatus::Cancelled as u8;
    accounts.order.set_inner(&order)?;

    Ok(())
}
