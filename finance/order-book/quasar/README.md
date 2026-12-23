# Solana Order Book Exchange (Quasar)

A [central limit order book (CLOB)](https://www.investopedia.com/terms/l/limitorderbook.asp) on Solana, the market
structure NYSE, NASDAQ, CME, and onchain venues like Phoenix and OpenBook run on. Users post buy or sell
offers at prices they pick; the program matches crossing offers in **price-time priority** and settles the
resulting token movements.

This is a [Quasar](https://github.com/blueshift-gg/quasar) port of the Anchor example in
[`../anchor`](../anchor). Quasar is a zero-copy, `no_std`, zero-allocation Solana framework with Anchor-like
syntax (`#[program]`, `#[derive(Accounts)]`, `#[account]`) that compiles to a much smaller binary. Both builds
use the **same program ID** (`C69UJ8irfmHq5ysyLek7FKApHR86FBeupiz4JnoyPzzx`), so offchain tooling and PDA
derivations work against either unchanged. The Anchor README carries the full conceptual walkthrough; this one
focuses on how the program works and what the Quasar port does differently.

## What the program does

Two users want to swap tokens at prices they each chose. **Alice** holds USDC (the *quote* mint, the pricing
unit) and wants to buy NVDAx (the *base* mint, the asset being priced), but only at 900 USDC/share or lower.
**Bob** holds NVDAx and will sell at 900 or higher. They post a **bid** and an **ask**; when the prices cross,
the program fills them.

- The party whose order **rests** on the book first is the **maker**.
- The party whose order arrives and **crosses** the resting order is the **taker**.

A fill always clears at the **maker's** posted price (standard CLOB rule): the taker gets price improvement
versus their own limit. The taker pays a fee (in basis points) routed to a fee vault; the maker's proceeds are
credited net of that fee.

Funds are held in **program-owned vaults** (the market PDA is their token authority) from the moment an order
locks them until settlement. There is no admin escape hatch: the market authority can only withdraw
accumulated **fees**, never user balances. The deployed program bytecode is the only thing that can move vault
funds, and it moves them only along the place / cancel / settle paths below.

## Accounts and PDAs

- `Market` (PDA, seeds `["market", base_mint, quote_mint, creator, market_id]`, with `market_id` as 8 little-endian bytes): One market for a trading pair. Stores its creator as `authority`, its `market_id`, config + vault addresses. Its PDA is the vaults' token authority.
- `OrderBook` (at a public key the client generates, not a PDA): Two critbit slabs (bids + asks), ~180 KB, each holding 512 orders: every order after the first adds a leaf and an inner node to a 1024-node tree. Zero-copy. Bound to its market by the market's stored `order_book`.
- `MarketUser` (PDA, seeds `["market_user", market, owner]`): Per-user, per-market. Tracks open order ids and `unsettled_*` balances owed back to the user.
- `Order` (PDA, seeds `["order", market, order_id]`): One order. `order_id` is the book's monotonic counter at placement time.
- `base_vault` / `quote_vault` (token accounts, PDAs at seeds `["base_vault", market]` and `["quote_vault", market]`): Hold locked funds while orders are open. Market PDA is the authority.
- `fee_vault` (token account, PDA at seeds `["fee_vault", market]`): Accumulates taker fees (quote mint). Kept separate so user balances and fees can't be confused.

The order book is **not** a PDA. Solana caps inner-CPI account allocations at 10 KB, so a ~180 KB account can't
be created with an `init` constraint: the client calls `system_program::create_account` directly (sizing it to
`ORDER_BOOK_ACCOUNT_SIZE`, program-owned, zeroed) and passes it to `initialize_market`, which verifies and
initializes it in place.

## The two-lot pricing model

Both sides of the book are denominated in **lots**, mirroring Serum/OpenBook, so `price` and `quantity` read
as human numbers regardless of each mint's decimals:

```
raw_base  = quantity × base_lot_size
raw_quote = quantity × price × quote_lot_size
```

Choose `base_lot_size = 10^max(d_base − d_quote, 0)` and `quote_lot_size = 10^max(d_quote − d_base, 0)`. For
NVDAx (8 decimals) / USDC (6 decimals): `base_lot_size = 100`, `quote_lot_size = 1`, so `price = 100` means
100 USDC-units per base lot and `tick_size = 1` is one atomic increment.

## Instruction lifecycle

- `initialize_market`: Create the `Market` PDA, the two vaults, and the fee vault; initialize the pre-created order-book account. Any wallet can call it. The signer `authority` is the market's creator and becomes its authority. The last argument, `market_id`, is a number the creator picks: the market's address comes from the two tokens, the creator's address and `market_id`.
- `initialize_market_user`: Create a caller's `MarketUser` for a market.
- `place_order`: Lock funds, cross the opposing side in price-time priority, credit fills to maker/taker `unsettled_*`, route the taker fee, and rest any remainder.
- `cancel_order`: Credit an open order's locked remainder back to the owner's `unsettled_*` and remove it from the book.
- `settle_funds`: Move a user's `unsettled_*` balances out of the vaults into their token accounts.
- `withdraw_fees`: Authority-only: drain the fee vault to the authority's token account.
- `pause_market` / `resume_market`: Authority-only: clear and set `Market.is_active`. While it is clear, `place_order` is refused with `MarketPaused`; `cancel_order`, `settle_funds` and `withdraw_fees` do not read the flag, so a pause stops new orders and nothing else, and every token a trader locked or was owed before the pause can still leave the vaults during it.
- `close_order`: Close a Filled or Cancelled order's account and return its rent to the owner, who signs. Both statuses have already left the slab and the owner's open-order list, and a cancel has already credited its refund, so nothing refers to the account. An Open or PartiallyFilled order gets `OrderNotClosable`: cancel it first.
- `close_market_user`: Close the owner's `MarketUser` and return its rent, when `open_orders_len` is zero and both `unsettled_*` balances are zero (an open order would still credit it, and an unsettled balance is owed through it); otherwise `MarketUserNotClosable`. The owner can register again later. Both handlers refuse any signer but the owner with `Unauthorized`.

`place_order` takes `side` (`0` = bid, `1` = ask), `price`, `quantity`, and `order_id`. The caller passes the
resting maker orders to cross as **remaining accounts**, in pairs of `(maker_order, maker_market_user)`, in the
book's price-time priority. `order_id` must equal the book's current `next_order_id` (the program verifies it),
so the client derives the `Order` PDA deterministically.

When the order will rest on a side that already holds its 512 orders, it must beat that side's worst price (a
higher bid or a lower ask; equal is not better, because the resting order was there first), or it fails with
`OrderBookFull`. When it does, the worst order is **evicted**: refunded to its owner's `unsettled_*` exactly as
`cancel_order` would, removed from the book and its owner's open orders, and stamped `Cancelled`. The caller
passes that order and its owner's `MarketUser` after the maker pairs, or only the order when it is their own.
Without eviction, anyone willing to lock the minimum order size and pay rent 512 times could fill a side with
orders far from the spread and keep every new order on that side out; with it, the orders that go are the ones
least likely to fill.

Fills never transfer tokens directly to the counterparty; they credit `unsettled_*` balances that each user
drains later via `settle_funds`. This keeps the per-fill account footprint small (no maker ATAs in the fill
path), as in OpenBook v2.

## The matching engine

Each side of the book is a **critbit tree** (radix trie) ported from
[openbook-v2](https://github.com/openbook-dex/openbook-v2) (MIT; see `src/state/slab/LICENSE-OPENBOOK`). Leaves
carry the resting order's price, remaining quantity, owner, and id; a 128-bit key packs `[price][seq_num]` so an
in-order walk yields best-price-first, and within a price level the sequence number preserves time priority.
Insert, remove, and best-price lookup are all sub-linear, so matching stays cheap as depth grows.

## What the Quasar port does differently

The trading logic, fee model, lot math, and matching engine are identical to the Anchor build. The differences
are all consequences of Quasar being zero-copy, `no_std`, and zero-allocation:

- **The order book is accessed by casting raw account bytes.** Anchor uses `AccountLoader<OrderBook>`; Quasar
  has no `AccountLoader`, so `initialize_market` / `place_order` / `cancel_order` cast the account's byte region
  (`UncheckedAccount::data_mut()`) to `&mut OrderBook` with `bytemuck` (an 8-byte discriminator guards against a
  wrong account). The slab code is otherwise a near-verbatim port.
- **`MarketUser.open_orders` is a fixed `[u8; 160]` (20 packed u64s) plus a length**, not a borsh `Vec<u64>`. A
  resizable field would make the account dynamic, which is awkward to mutate on the maker side where the account
  arrives as a remaining account. The fixed buffer keeps every mutation an in-place write.
- **The slab is heap-free.** Its transient traversal stack is a fixed array (a critbit tree over 128-bit keys is
  at most 128 nodes deep), and two write-only stacks the upstream carried were dropped. A single `place_order`
  crosses at most `MAX_FILLS` (16) resting orders; any remainder rests on the book for a later order to cross.
- **Maker accounts are read from one `Remaining<UncheckedAccount>` list.** Quasar 0.2.0 checks every remaining
  account as the same wrapper, and the list mixes `Order` and `MarketUser` accounts, so `place_order` checks each
  one's owner, discriminator and layout itself (`state::read_stored`) before it edits it. Quasar 0.2.0 refuses an
  account that appears twice in one instruction, so one `place_order` can cross at most one order per maker, and
  a taker cannot cross their own resting order.
- **The vaults are created by hand.** Quasar 0.2.0's `init(..), token(..)` cannot create a token account at a PDA,
  so `initialize_market` creates each vault at its PDA with `system::create` and initializes it with a hand-built
  `InitializeAccount3`. The vault transfers are hand-built `TransferChecked` calls too (`src/token_calls.rs`).
- **`side` and order status/side enums are stored as `u8`** (zero-copy accounts hold POD scalars). The `u8`
  wire encoding of `side` matches the Anchor build's borsh enum discriminant.

## Safety and custody

- Every vault transfer out is signed by the **market PDA** via `invoke_signed`; only the deployed program can
  move locked funds.
- `settle_funds` zeroes a user's `unsettled_*` counters and pays out the amounts they held, so a second call has
  nothing to pay.
- `place_order` binds every market-owned account (`base_vault`, `quote_vault`, `fee_vault`, both mints, the
  order book) to the addresses stored on the `Market` PDA with `has_one`, so a caller can't substitute the fee
  vault for a user vault and drain fees.
- Taker fees use **ceiling** division, rounding in the program's favor so many tiny fills can't leak a minor
  unit to the maker.
- A full side **evicts its worst order** for a better one instead of refusing every new order, so filling the
  book with far-off orders cannot shut a market (see the lifecycle section).
- **A pause stops new orders only.** `pause_market` clears `is_active`, and `place_order` is the only handler
  that reads it. Cancels, settlements and fee withdrawals never check the flag, so nobody's tokens are locked in
  a paused market. Only the market authority can pause or resume (`NotMarketAuthority` otherwise).
- **Anyone can create a market, and nobody can take another creator's address.** A market's address comes from
  its two tokens, its creator's address and `market_id`, a number the creator picks. Every creator has their own
  addresses for a pair, and a creator who wants a second market for the same pair picks a different `market_id`,
  so many markets can exist for one pair. A market's address says who created it: a trader who trusts Maria's
  market derives its address from Maria's wallet and cannot be handed Mallory's market in its place. The fee, lot
  sizes and authority are fixed when the market is created, and the same creator, pair and `market_id` cannot be
  created twice (the System Program refuses with `AccountAlreadyInUse`).

## Building and testing

Requires the [Solana toolchain](https://docs.anza.xyz/cli/install) (for `cargo build-sbf`) and the
[Quasar CLI](https://github.com/blueshift-gg/quasar):

```sh
cargo install --git https://github.com/blueshift-gg/quasar --rev 1515a67 quasar-cli --locked
quasar build          # compiles the program to target/deploy/quasar_order_book.so
cargo test            # quasar-test integration tests (they load the compiled .so)
```

`quasar build` must run before `cargo test`: the tests load the compiled `.so` into the Quasar 0.2.0
`quasar-test` harness, which runs it under Mollusk. The suite in `tests/order_book.rs` drives the full lifecycle (initialize a market, create users, rest an ask, cross it with a
bid, settle both sides, and withdraw the fee), asserting onchain state, token balances, and fee accounting at
each step, plus an authorization rejection. Four tests cover open market creation:
`each_creator_gets_their_own_market_for_a_pair` (Mallory creates a market for a pair, then Alice creates one for
the same pair and `market_id`, at a different address and with her own fee),
`one_creator_can_create_two_markets_for_a_pair`, `creating_the_same_market_twice_fails` (the System Program's
`AccountAlreadyInUse`) and `creator_of_one_market_is_not_the_authority_of_another` (Mallory, with her own market
for the pair, gets `NotMarketAuthority` on Maria's market). Five eviction tests fill the bid side with 512 bids and check that a
worse or equal bid is refused, a better bid evicts the worst and rests, the evicted owner settles their refund,
wrong or missing evicted accounts are rejected, and a trader can evict their own worst order. Five pause tests
check that a paused market refuses a new order with `MarketPaused` and locks nothing, still cancels and settles
a resting order, still pays out a fill and withdraws the fee, takes orders again after `resume_market`, and
refuses a trader signing either handler with `NotMarketAuthority`.
Nine closing tests check that `close_order` returns a cancelled and a filled order's rent to its owner and
refuses a resting order, a partially filled order and a non-owner, and that `close_market_user` returns an idle
account's rent (and lets the owner register again) and refuses an account with an open order, one with an
unsettled balance, and a non-owner.

## Extending

- **Self-trade prevention:** reject or cancel-back when a taker would cross their own resting order.
- **Post-only / IOC / FOK** order types by gating the rest-vs-cancel behaviour on a flag.
- **Multiple fee tiers** keyed on the taker's `MarketUser`.
