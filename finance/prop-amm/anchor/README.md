# Solana Prop AMM (Anchor)

> [!NOTE]
> This is the **Anchor v2** copy of this example. Every `anchor` command on this page
> needs the v2 CLI: `cargo install anchor-cli --version 2.0.0-rc.4 --locked` (avm has
> no prebuilt binary for this pre-release). The Anchor v1 version of this example is in
> [`../anchor-v1`](../anchor-v1/).

An oracle-quoted **proprietary AMM** on Solana: a market-making firm funds a
trading venue with its own capital and quotes both sides of it. Anyone can buy
the base token at the oracle price plus a spread, or sell at the oracle price
minus it. There is no pricing curve, there are no liquidity providers, and
there are no pool shares: the operator is the only capital in the market,
which is the property that gives the design its name. This is the
architecture behind venues like Lifinity (the pioneer), SolFi, HumidiFi,
ZeroFi, Tessera, and Obric, which collectively fill most Solana swap volume
via Jupiter routing rather than their own user interfaces.

## Programs

- **`prop-amm`**: the market. One operator, one base/quote pair, one oracle
  feed, two vaults, six instruction handlers.
- **`mock-price-feed`**: a minimal stand-in for an oracle's
  price feed, so tests can drive deterministic price scenarios. Not for
  production.

## Key Financial Concepts

### Proprietary market making

A constant-product AMM crowdsources its capital from liquidity providers and
pays them fees; its price is a function of its reserves. A prop AMM inverts
all of it: the firm quotes prices taken from an oracle, earns the spread
instead of a fee, and risks only its own inventory. Because the price does
not depend on the pool's balances, big trades pay the same unit price as
small ones (no price impact), and there is nothing for a sandwich attacker to
squeeze: the classic front-run/back-run pattern needs a price that moves
with each trade.

### The quote: oracle, spread, bid and ask

The market pins an oracle feed at creation. Every swap reads the current
price and applies the operator's `spread_bps` each way: buyers of the base
token pay the **ask** (oracle plus spread, rounded up), sellers receive the
**bid** (oracle minus spread, rounded down). Output amounts floor. Every
rounding direction favors the market, and after the math the handler asserts
the invariant those roundings guarantee: the value leaving the vaults, at the
raw oracle price, never exceeds the value coming in.

### Inventory, not liquidity

The vault balances are not a pricing input; they only bound what the market
can deliver. A swap bigger than the inventory is rejected whole
(`InsufficientInventory`) rather than partially filled or mispriced. The
operator deposits and withdraws inventory freely, including all of it, at any
time. Nobody else has a claim on the vaults, so there is no share mint, no
pro-rata withdrawal math, and no inflation attack surface: the empty-pool
games that plague shared pools need shares to dilute, and there are none.

### Adverse selection and pulled quotes

A market maker's enemy is informed flow: traders who know the price is about
to move and hit the stale side of the quote. The two defenses this program
ships are the oracle gates (below) and `set_quote`, which lets the operator
widen the spread or pause quoting entirely. Real prop AMMs do exactly this:
during fast markets their quotes vanish and return minutes later.

### Oracle staleness and confidence

Every swap re-validates the feed: the feed account must be owned by the
program the market recorded at creation (`PriceFeedNotFromOracle` otherwise;
the layout alone says nothing about who wrote the bytes), the price must be
positive, at the pinned scale, no older than 150 slots (~1 minute), stamped
after the most recent cluster restart (the `LastRestartSlot` sysvar; a halt
passes hours of wall-clock time in zero slots), and its confidence band must
be inside `max_confidence_bps`. For this design the staleness bound is not
hygiene, it is the business: a quote priced off an old number is a free
option for whoever notices first.

## Program Flow

### Participants

- **Maria** operates the market-making firm.
- **Alice** and **Bob** trade NVDAx (tokenized NVIDIA stock, 8 decimals)
  against USDC (6 decimals).
- The oracle quotes NVDAx at **$165** with 8 decimals of scale.

### Step 1: Maria opens the market

`initialize_market` creates the `Market` account and the two vaults, which
the market account itself owns and signs for, and pins the oracle feed, the
program that owns it (`price_feed_program`, read from the feed account's
owner), its scale, a 10 bps spread, and a 1% confidence limit.

Anyone can create a market, and the wallet that signs becomes its operator
for good: the `Market` account stores it in `operator` and no instruction
changes it. The instruction takes a `market_id`, a number the creator picks,
and the market's address is derived from the seeds `"market"`, the base
token's mint address, the quote token's mint address, the creator's address,
and `market_id` as 8 little-endian bytes. Because the creator's address is
one of the seeds, each wallet has its own market addresses for a pair: if
Mallory creates an NVDAx/USDC market first, with any `market_id`, Maria's
market is still free at the address her wallet and her `market_id` give.
Because `market_id` is a seed too, Maria can run a second NVDAx/USDC market
with a different number, for example one with a wider spread. `market_id` is
stored on the market, and every other instruction re-derives the market's
address from the stored tokens, operator and `market_id`.

Creating a market gives its creator nothing on anyone else's market. Mallory
operates the market she created and no other: `deposit_inventory`,
`withdraw_inventory`, `set_quote` and `close_market` each check the signer
against the `operator` stored on the market they are given. A trader or an
aggregator chooses a market by its address, so they should read the operator,
oracle feed and spread stored on it before trading against it.

The accounts, in order: `operator` (signer, pays the rent), `market`,
`base_mint`, `quote_mint`, `oracle_feed`, `base_vault`, `quote_vault`,
`token_program`, `associated_token_program`, `system_program`. The arguments
are `market_id` and the market's parameters.

### Step 2: Maria stocks the inventory

`deposit_inventory` moves 1,000 NVDAx and 200,000 USDC of the firm's own
tokens into the vaults. No shares are minted to anyone, because there is
nobody else to account for.

### Step 3: Alice buys 5 NVDAx at the ask

At $165 with a 10 bps spread the ask is $165.165. Alice's `swap`
(`Direction::BuyBase`) spends exactly 825.825 USDC for 5 NVDAx;
whether she bought 1 or 500, the unit price would be the same. The fill is
exact in USDC's six decimals because the ask has three decimal places of a
dollar, and 5 is a whole number of NVDAx whatever the token's decimals: the
quote math scales the base and quote amounts by their own mints' decimals,
which need not match.

### Step 4: Bob sells 5 NVDAx at the bid

The bid is $164.835, so Bob's `swap` (`Direction::SellBase`) receives
exactly 824.175 USDC. A round trip through both sides costs exactly the
1.65 USDC spread: the spread is the fee, and it lands in the inventory,
not in a fee ledger.

### Step 5: The oracle reprices; the quote follows

The feed moves to $170 and the very next swap prices at $170.17 ask. No
arbitrageur had to walk the price there trade by trade, which is how a curve
AMM gets from one price to another.

### Step 6: Volatility: Maria widens the spread, then pulls quotes

`set_quote(50, false)` re-prices the market at a 50 bps spread;
`set_quote(50, true)` pauses it entirely, and swaps fail with
`MarketPaused` until she returns.

### Step 7: Maria withdraws her inventory

`withdraw_inventory` returns every token in both vaults to the firm. The
market still exists but rejects fills: an empty prop AMM refuses rather than
misprices.

### Step 8: Maria closes the market

`close_market` closes both vaults and the `Market` account and returns all
three rents to Maria, who paid them at `initialize_market`. Only the operator
can call it (`address = market.operator`, as on `withdraw_inventory`), and it refuses with
`InventoryNotEmpty` while either vault holds a single minor unit, including
tokens someone sent straight to a vault: she withdraws them first.

## Design notes and further reading

- Production prop AMMs on Solana are closed-source and considerably more
  sophisticated: they blend multiple price sources, run inventory-skewed
  quoting (shading the quote to reduce a lopsided inventory), and integrate
  with aggregators via quote APIs. The skeleton (operator capital, oracle
  price, spread, hard oracle gates) is this program.
- Lifinity's public design notes and the Helius write-up
  "Solana's Proprietary AMM Revolution" are good next reads.
- The oracle reader deliberately reads raw bytes at fixed offsets and
  documents how to read a Pyth `PriceUpdateV2` account
  instead in production.

## Limitations

- One flat spread both ways; no inventory skew, no size-dependent pricing.
- `paused` is the only circuit breaker; production venues also bound
  per-slot volume and single-fill size.

## Testing

```bash
anchor build
cargo test
```

The LiteSVM suite (`programs/prop-amm/tests/test_prop_amm.rs`) mints NVDAx
with 8 decimals and USDC with 6, verifies the quote math to the minor unit in
both directions, the exact round-trip spread, oracle repricing and re-quoting,
and that every gate shuts: slippage, staleness, a price from before a cluster
restart, confidence, a feed account owned by another program
(`test_swap_rejects_price_feed_from_another_program`), pause, zero amounts,
inventory bounds, parameter bounds, and operator access control. The
oracle reader's layout and value checks each have a test that drives a swap
into them: a zero or negative price (`test_swap_rejects_non_positive_price`),
a feed at another scale than the market pinned
(`test_swap_rejects_oracle_scale_mismatch`), and a feed account too short to
decode (`test_swap_rejects_oracle_data_too_short`); so does a buy too small
to deliver one minor unit (`test_swap_rejects_amount_that_rounds_to_zero`).
`test_close_market_returns_all_three_rents` closes an emptied market and
checks the operator gets the three rents back to the lamport;
`test_close_market_refuses_while_a_vault_holds_tokens` and
`test_close_market_rejects_non_operator` cover its refusals.
Four tests cover open creation. In
`test_mallory_creating_a_market_does_not_stop_maria_creating_hers` Mallory
creates a market for a pair first, with a 99.99% spread, and Maria then
creates hers for the same pair with the same `market_id` at a different
address. `test_one_operator_can_create_two_markets_for_the_same_pair` has
Maria open a second market with another `market_id`.
`test_mallory_cannot_operate_marias_market` gives Mallory her own market for
the pair and checks that she is still refused on Maria's by `set_quote`,
`deposit_inventory`, `withdraw_inventory` and `close_market`.
`test_creating_the_same_market_twice_fails` repeats one creator, pair and
`market_id` and expects the System Program's `AccountAlreadyInUse`. Every
other
refusal test asserts its error code: `assert_fails_with` for the program's
own errors and `assert_fails_with_anchor_error` for the constraint that keeps
the operator's instructions to the operator.

## FAQ

### What is a proprietary AMM on Solana?

A venue where a single market-making firm supplies all the capital and quotes both sides from an oracle price plus a spread, instead of pricing from pool reserves. The operator stocks it with `deposit_inventory`, traders call `swap`, and the operator adjusts or pauses the quote with `set_quote`. Venues like Lifinity, SolFi, and HumidiFi use this design.

### Who can create a market?

Anyone. The wallet that signs `initialize_market` becomes the market's operator and stays its operator. The market's address is derived from the two tokens, the creator's address and a `market_id` the creator picks, so two wallets creating a market for the same pair get two different addresses, and nobody can occupy the address another wallet's market will have. One wallet can run several markets for a pair by using different `market_id` values. Creating a market gives no control over anyone else's market: the operator instructions check the signer against the operator stored on the market.

### Why do trades have no price impact?

The price comes from the oracle, not from the pool's balances, so a large swap pays the same unit price as a small one. That also removes the sandwich-attack surface: front-running only pays when each trade moves the price.

### How does the operator make money?

The spread is the fee: buyers pay the oracle price plus `spread_bps`, sellers receive the oracle price minus it, and the difference accumulates in the operator's inventory. There is no separate fee ledger, and `withdraw_inventory` returns everything to the firm.

### What stops the venue from quoting a stale price?

Every `swap` re-validates the feed: the feed account must be owned by the program the market recorded at creation, and the price must be fresh (no older than 150 slots), stamped after the most recent cluster restart, at the pinned scale, and inside the configured confidence band. A stale quote is a free option for whoever notices first, so the staleness checks are the business model, not hygiene.
