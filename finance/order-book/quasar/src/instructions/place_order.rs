use quasar_lang::prelude::*;
use quasar_spl::prelude::*;

use crate::PlaceOrderArgs;
use crate::errors::OrderBookError;
use crate::state::{
    MAX_OPEN_ORDERS, Market, MarketUser, Order, OrderSide, OrderStatus, add_open_order,
    credit_unfilled_lock, load_order_book, load_order_book_mut, plan_fills, read_stored,
    remove_open_order, write_stored,
};
use crate::token_calls::transfer_checked;

// 10_000 bps == 100% - the universal rate convention on every major exchange.
const BASIS_POINTS_DENOMINATOR: u128 = 10_000;

// Remaining accounts arrive in groups of 2 per resting order we intend to
// cross: [maker_order, maker_market_user]. Fills land in the maker's
// unsettled_* balance (drained later via settle_funds), so the maker's ATAs
// aren't needed here - keeping the per-fill account footprint small, as in
// Openbook v2.
//
// When the order will rest on a side that is already full, the side's
// worst-priced order follows the maker pairs: [evicted_order,
// evicted_market_user]. When the worst order is the caller's own, only
// [evicted_order] is passed, matching the Anchor build, where the framework
// refuses a writable account that appears twice. Quasar 0.2.0 refuses every
// account that appears twice in an instruction, so one MarketUser can appear
// only once: see the eviction step below.

/// True when `price` is a better price than `other` for an order on `side`:
/// higher for a bid, lower for an ask. Equal is not better, because at equal
/// price the resting order has time priority.
fn is_better_price(side: OrderSide, price: u64, other: u64) -> bool {
    match side {
        OrderSide::Bid => price > other,
        OrderSide::Ask => price < other,
    }
}

/// raw token units for `lots × lot_size`, via a u128 intermediate so a
/// high-decimal mint can't overflow the multiply before it's range-checked.
fn raw_from_lots(lots: u64, lot_size: u64) -> Result<u64> {
    (lots as u128)
        .checked_mul(lot_size as u128)
        .ok_or(OrderBookError::NumericalOverflow)?
        .try_into()
        .map_err(|_| OrderBookError::NumericalOverflow.into())
}

/// raw quote units for `price × lots × quote_lot_size`.
fn quote_value(price: u64, lots: u64, quote_lot_size: u64) -> Result<u64> {
    (price as u128)
        .checked_mul(lots as u128)
        .ok_or(OrderBookError::NumericalOverflow)?
        .checked_mul(quote_lot_size as u128)
        .ok_or(OrderBookError::NumericalOverflow)?
        .try_into()
        .map_err(|_| OrderBookError::NumericalOverflow.into())
}

/// Taker fee on a fill's gross quote, rounded up (ceiling division) so the
/// program never leaks a minor unit to the maker across many tiny fills.
fn ceil_fee(gross_quote: u64, fee_basis_points: u16) -> Result<u64> {
    (gross_quote as u128)
        .checked_mul(fee_basis_points as u128)
        .ok_or(OrderBookError::NumericalOverflow)?
        .checked_add(BASIS_POINTS_DENOMINATOR - 1)
        .ok_or(OrderBookError::NumericalOverflow)?
        .checked_div(BASIS_POINTS_DENOMINATOR)
        .ok_or(OrderBookError::NumericalOverflow)?
        .try_into()
        .map_err(|_| OrderBookError::NumericalOverflow.into())
}

#[derive(Accounts)]
#[data(PlaceOrderArgs)]
pub struct PlaceOrderAccountConstraints {
    // `has_one` ties every market-owned account to the addresses recorded on
    // the Market PDA. Without has_one on the vaults/mints a caller could swap
    // fee_vault in for quote_vault (same mint + authority) and steer the fee
    // transfer to drain real fees instead of routing them in.
    #[account(
        has_one(fee_vault @ OrderBookError::InvalidFeeVault),
        has_one(base_vault @ OrderBookError::InvalidBaseVault),
        has_one(quote_vault @ OrderBookError::InvalidQuoteVault),
        has_one(base_mint @ OrderBookError::InvalidBaseMint),
        has_one(quote_mint @ OrderBookError::InvalidQuoteMint),
        has_one(order_book @ OrderBookError::InvalidOrderBook),
    )]
    pub market: Account<Market>,

    // Zero-copy order book, accessed by casting its raw bytes (see
    // state/order_book.rs). Not a PDA - bound to `market` via has_one.
    #[account(mut)]
    pub order_book: UncheckedAccount,

    // The order id is supplied as instruction data so its PDA can be derived
    // here at parse time; the handler verifies it equals the book's
    // `next_order_id` before use, so it is not a free parameter.
    #[account(init(payer = owner), seeds(market, data.order_id))]
    pub order: Pda<Account<Order>>,

    #[account(mut, seeds(market, owner, bump = market_user.bump()))]
    pub market_user: Pda<Account<MarketUser>>,

    #[account(mut)]
    pub base_vault: InterfaceAccount<TokenAccount>,
    #[account(mut)]
    pub quote_vault: InterfaceAccount<TokenAccount>,
    #[account(mut)]
    pub fee_vault: InterfaceAccount<TokenAccount>,
    #[account(mut)]
    pub user_base_account: InterfaceAccount<TokenAccount>,
    #[account(mut)]
    pub user_quote_account: InterfaceAccount<TokenAccount>,

    pub base_mint: InterfaceAccount<Mint>,
    pub quote_mint: InterfaceAccount<Mint>,

    #[account(mut)]
    pub owner: Signer,

    pub rent: Sysvar<Rent>,
    pub token_program: Program<Token>,
    pub system_program: Program<SystemProgram>,

    // The maker pairs, then the evicted order's accounts. They hold two kinds
    // (Order and MarketUser) and `Remaining<W>` checks every account as one
    // wrapper, so they load unchecked and `read_stored` checks each as the
    // kind its position calls for.
    #[account(mut)]
    pub makers: Remaining<UncheckedAccount>,
}

#[inline(always)]
pub fn handle_place_order(
    accounts: &mut PlaceOrderAccountConstraints,
    side_byte: u8,
    price: u64,
    quantity: u64,
    order_id_arg: u64,
) -> Result<()> {
    let side = OrderSide::from_u8(side_byte).ok_or(OrderBookError::InvalidSide)?;

    require!(accounts.market.is_active(), OrderBookError::MarketPaused);
    require!(price > 0, OrderBookError::InvalidPrice);

    let tick_size = accounts.market.tick_size();
    require!(
        price.is_multiple_of(tick_size),
        OrderBookError::InvalidTickSize
    );

    let min_order_size = accounts.market.min_order_size();
    require!(
        quantity >= min_order_size,
        OrderBookError::BelowMinOrderSize
    );

    require!(
        (accounts.market_user.open_orders_len() as usize) < MAX_OPEN_ORDERS,
        OrderBookError::TooManyOpenOrders
    );

    let quote_lot_size = accounts.market.quote_lot_size();
    let base_lot_size = accounts.market.base_lot_size();
    let fee_basis_points = accounts.market.fee_basis_points();
    let market_bump = accounts.market.bump();
    let base_mint_addr = *accounts.market.base_mint();
    let creator_addr = *accounts.market.authority();
    let market_id = accounts.market.market_id();
    let quote_mint_addr = *accounts.market.quote_mint();
    let market_key = *accounts.market.address();
    let owner_bytes = accounts.owner.address().to_bytes();

    // ---------------------------------------------------------------
    // Lock the funds the order would need if fully filled. Bids lock quote
    // (price × quantity × quote_lot_size); asks lock base (quantity ×
    // base_lot_size). Matching consumes from this locked pot; any unmatched
    // remainder rests with its lock in place.
    // ---------------------------------------------------------------
    match side {
        OrderSide::Bid => {
            let amount = quote_value(price, quantity, quote_lot_size)?;
            let decimals = accounts.quote_mint.decimals();
            transfer_checked(
                &accounts.token_program,
                &mut accounts.user_quote_account,
                &accounts.quote_mint,
                &mut accounts.quote_vault,
                &accounts.owner,
                amount,
                decimals,
            )
            .invoke()?;
            // The transfer was built by hand, so the quote vault is checked
            // again before the fee transfer below passes it.
            accounts.quote_vault.reload()?;
        }
        OrderSide::Ask => {
            let amount = raw_from_lots(quantity, base_lot_size)?;
            let decimals = accounts.base_mint.decimals();
            transfer_checked(
                &accounts.token_program,
                &mut accounts.user_base_account,
                &accounts.base_mint,
                &mut accounts.base_vault,
                &accounts.owner,
                amount,
                decimals,
            )
            .invoke()?;
        }
    }

    // ---------------------------------------------------------------
    // Plan fills against the resting side, verifying the caller passed the
    // order id that matches the book's counter (so the Order PDA the client
    // derived is the one the book will assign).
    // ---------------------------------------------------------------
    let plan = {
        let order_book = load_order_book(accounts.order_book.data())?;
        require!(
            order_book.next_order_id == order_id_arg,
            OrderBookError::OrderIdMismatch
        );
        plan_fills(order_book, side, price, quantity)
    };

    // ---------------------------------------------------------------
    // Apply fills: credit maker/taker balances, route the taker fee, and stamp
    // the maker Order accounts. Each fill's maker accounts arrive as a
    // remaining-account pair in price-time-priority order, so they are read
    // off the remaining accounts in turn.
    // ---------------------------------------------------------------
    let mut taker_base_received: u64 = 0;
    let mut taker_quote_rebate: u64 = 0;
    let mut taker_quote_received: u64 = 0;
    // Aggregate per-fill fees into one transfer at the end - halves CU cost
    // vs one CPI per fill.
    let mut total_fee_quote: u64 = 0;

    for &fill in plan.fills.iter().take(plan.count) {
        let mut maker_order_acc = accounts
            .makers
            .next()
            .ok_or(OrderBookError::MissingMakerAccounts)??;
        let mut maker_user_acc = accounts
            .makers
            .next()
            .ok_or(OrderBookError::MissingMakerAccounts)??;

        // Validate owner (== this program) + discriminator, and copy out each
        // account's state to edit.
        let mut maker_order: Order = read_stored(&maker_order_acc)?;
        let mut maker_user: MarketUser = read_stored(&maker_user_acc)?;

        require!(
            maker_order.order_id == fill.maker_order_id,
            OrderBookError::MakerAccountMismatch
        );
        require!(
            maker_order.market == market_key,
            OrderBookError::MakerAccountMismatch
        );
        require!(
            maker_order.owner == maker_user.owner,
            OrderBookError::MakerOwnerMismatch
        );
        require!(
            maker_user.market == market_key,
            OrderBookError::MakerAccountMismatch
        );

        // Fee model (maker-funded, no extra taker deposit):
        //   gross = fill_price × fill_quantity × quote_lot_size
        //   fee   = ceil(gross × fee_bps / 10_000)
        //   maker gets gross - fee, fee_vault gets fee, taker pays gross net
        //   out of their pre-locked quote.
        let gross_quote = quote_value(fill.fill_price, fill.fill_quantity, quote_lot_size)?;
        let fee_quote = ceil_fee(gross_quote, fee_basis_points)?;
        // Defensive: fees are a fraction of gross. `fee_bps <= 10_000` is
        // enforced at init, so this should be unreachable.
        require!(fee_quote <= gross_quote, OrderBookError::NumericalOverflow);

        match side {
            // Taker Bid, resting Ask. Taker pays quote, gets base.
            OrderSide::Bid => {
                let net_quote_to_maker = gross_quote
                    .checked_sub(fee_quote)
                    .ok_or(OrderBookError::NumericalOverflow)?;
                maker_user.unsettled_quote = maker_user
                    .unsettled_quote
                    .checked_add(net_quote_to_maker)
                    .ok_or(OrderBookError::NumericalOverflow)?;

                let base_from_fill = raw_from_lots(fill.fill_quantity, base_lot_size)?;
                taker_base_received = taker_base_received
                    .checked_add(base_from_fill)
                    .ok_or(OrderBookError::NumericalOverflow)?;

                // Price improvement: taker locked (price × qty) but only needs
                // (fill_price × qty) for this fill; refund the difference.
                let locked_for_this_fill = quote_value(price, fill.fill_quantity, quote_lot_size)?;
                let rebate = locked_for_this_fill
                    .checked_sub(gross_quote)
                    .ok_or(OrderBookError::NumericalOverflow)?;
                taker_quote_rebate = taker_quote_rebate
                    .checked_add(rebate)
                    .ok_or(OrderBookError::NumericalOverflow)?;
            }
            // Taker Ask, resting Bid. Taker gives base, gets quote.
            OrderSide::Ask => {
                let base_from_fill = raw_from_lots(fill.fill_quantity, base_lot_size)?;
                maker_user.unsettled_base = maker_user
                    .unsettled_base
                    .checked_add(base_from_fill)
                    .ok_or(OrderBookError::NumericalOverflow)?;

                let net_quote_to_taker = gross_quote
                    .checked_sub(fee_quote)
                    .ok_or(OrderBookError::NumericalOverflow)?;
                taker_quote_received = taker_quote_received
                    .checked_add(net_quote_to_taker)
                    .ok_or(OrderBookError::NumericalOverflow)?;
            }
        }

        total_fee_quote = total_fee_quote
            .checked_add(fee_quote)
            .ok_or(OrderBookError::NumericalOverflow)?;

        // Update the maker Order: bump filled_quantity, flip status.
        maker_order.filled_quantity = maker_order
            .filled_quantity
            .checked_add(fill.fill_quantity)
            .ok_or(OrderBookError::NumericalOverflow)?;
        let maker_fully_filled = maker_order.filled_quantity >= maker_order.original_quantity;
        maker_order.status = if maker_fully_filled {
            OrderStatus::Filled as u8
        } else {
            OrderStatus::PartiallyFilled as u8
        };
        if maker_fully_filled {
            remove_open_order(
                &mut maker_user.open_orders,
                &mut maker_user.open_orders_len,
                maker_order.order_id,
            );
        }

        write_stored(&mut maker_order_acc, &maker_order)?;
        write_stored(&mut maker_user_acc, &maker_user)?;
    }

    // ---------------------------------------------------------------
    // Apply the planned fills to the book (decrement remaining qty / remove
    // fully-filled leaves).
    // ---------------------------------------------------------------
    let maker_side = side.opposite();
    {
        let order_book = load_order_book_mut(accounts.order_book.data_mut())?;
        for fill in plan.fills.iter().take(plan.count) {
            order_book.apply_fill_to_maker(
                maker_side,
                fill.maker_order_id,
                fill.fill_price,
                fill.fill_quantity,
            )?;
        }
    }

    // Move accumulated fee from quote_vault → fee_vault (one CPI signed by the
    // market PDA).
    if total_fee_quote > 0 {
        let seeds = Market::seeds(&base_mint_addr, &quote_mint_addr, &creator_addr, &market_id)
            .with_bump(market_bump);
        let decimals = accounts.quote_mint.decimals();
        transfer_checked(
            &accounts.token_program,
            &mut accounts.quote_vault,
            &accounts.quote_mint,
            &mut accounts.fee_vault,
            &accounts.market,
            total_fee_quote,
            decimals,
        )
        .invoke_signed(&seeds)?;
    }

    // The taker's own balances, credited below with the fills, and with the
    // refund if the order evicted is their own.
    let mut taker_user: MarketUser = read_stored(&*accounts.market_user)?;

    // ---------------------------------------------------------------
    // Eviction. A full side would otherwise refuse every new resting order,
    // so anyone with the capital could hold all of its slots with orders
    // nobody will fill. Instead, an order that beats the side's worst price
    // removes that worst order and takes its slot. The evicted order is
    // treated exactly like a cancel: its unfilled lock is credited to its
    // owner's unsettled balance, and it is stamped Cancelled. An order that
    // does not beat the worst price is still refused with OrderBookFull.
    // ---------------------------------------------------------------
    let order_to_evict = if plan.taker_remaining > 0 {
        let order_book = load_order_book(accounts.order_book.data())?;
        if order_book.is_side_full(side) {
            let (worst_order_id, worst_price) = order_book
                .worst(side)
                .ok_or(OrderBookError::OrderBookFull)?;
            require!(
                is_better_price(side, price, worst_price),
                OrderBookError::OrderBookFull
            );
            Some(worst_order_id)
        } else {
            None
        }
    } else {
        None
    };

    if let Some(worst_order_id) = order_to_evict {
        // The evicted order's accounts follow the maker pairs, which the
        // loop above has read.
        let mut evicted_order_acc = accounts
            .makers
            .next()
            .ok_or(OrderBookError::MissingEvictedAccounts)??;
        let mut evicted_order: Order = read_stored(&evicted_order_acc)?;
        require!(
            evicted_order.order_id == worst_order_id,
            OrderBookError::EvictedAccountMismatch
        );
        require!(
            evicted_order.market == market_key,
            OrderBookError::EvictedAccountMismatch
        );

        if evicted_order.owner == *accounts.owner.address() {
            // The worst order is the taker's own: credit their snapshot,
            // which is written back below.
            credit_unfilled_lock(
                &evicted_order,
                base_lot_size,
                quote_lot_size,
                &mut taker_user,
            )?;
            remove_open_order(
                &mut taker_user.open_orders,
                &mut taker_user.open_orders_len,
                evicted_order.order_id,
            );
        } else {
            let mut evicted_user_acc = accounts
                .makers
                .next()
                .ok_or(OrderBookError::MissingEvictedAccounts)??;
            let mut evicted_user: MarketUser = read_stored(&evicted_user_acc)?;
            require!(
                evicted_user.owner == evicted_order.owner,
                OrderBookError::EvictedAccountMismatch
            );
            require!(
                evicted_user.market == market_key,
                OrderBookError::EvictedAccountMismatch
            );
            credit_unfilled_lock(
                &evicted_order,
                base_lot_size,
                quote_lot_size,
                &mut evicted_user,
            )?;
            remove_open_order(
                &mut evicted_user.open_orders,
                &mut evicted_user.open_orders_len,
                evicted_order.order_id,
            );
            write_stored(&mut evicted_user_acc, &evicted_user)?;
        }

        {
            let order_book = load_order_book_mut(accounts.order_book.data_mut())?;
            require!(
                order_book.remove_from(side, worst_order_id),
                OrderBookError::OrderNotFound
            );
        }
        evicted_order.status = OrderStatus::Cancelled as u8;
        write_stored(&mut evicted_order_acc, &evicted_order)?;
    }

    // ---------------------------------------------------------------
    // Allocate the taker's order id (rolling the book counter) and rest any
    // unmatched remainder on the book.
    // ---------------------------------------------------------------
    let timestamp = Clock::get()?.unix_timestamp;
    let order_id = {
        let order_book = load_order_book_mut(accounts.order_book.data_mut())?;
        let id = order_book.allocate_order_id()?;
        if plan.taker_remaining > 0 {
            require!(
                !order_book.is_side_full(side),
                OrderBookError::OrderBookFull
            );
            order_book.place_resting(
                side,
                price,
                plan.taker_remaining,
                owner_bytes,
                id,
                timestamp,
            )?;
        }
        id
    };

    // Apply the taker's accumulated deltas + track the resting order.
    taker_user.unsettled_base = taker_user
        .unsettled_base
        .checked_add(taker_base_received)
        .ok_or(OrderBookError::NumericalOverflow)?;
    taker_user.unsettled_quote = taker_user
        .unsettled_quote
        .checked_add(taker_quote_rebate)
        .ok_or(OrderBookError::NumericalOverflow)?
        .checked_add(taker_quote_received)
        .ok_or(OrderBookError::NumericalOverflow)?;
    if plan.taker_remaining > 0 {
        add_open_order(
            &mut taker_user.open_orders,
            &mut taker_user.open_orders_len,
            order_id,
        );
    }
    accounts.market_user.set_inner(&taker_user)?;

    // Stamp the taker's Order PDA. checked_sub, not saturating: a remainder
    // larger than the original would be a real matching-engine bug.
    let filled_quantity = quantity
        .checked_sub(plan.taker_remaining)
        .ok_or(OrderBookError::NumericalOverflow)?;
    let status = if plan.taker_remaining == 0 {
        OrderStatus::Filled
    } else if plan.taker_remaining < quantity {
        OrderStatus::PartiallyFilled
    } else {
        OrderStatus::Open
    };
    let bump = accounts.order.bump();
    accounts.order.set_inner(&Order {
        market: market_key,
        owner: *accounts.owner.address(),
        order_id,
        side: side_byte,
        price,
        original_quantity: quantity,
        filled_quantity,
        status: status as u8,
        timestamp,
        bump,
    })?;

    Ok(())
}
