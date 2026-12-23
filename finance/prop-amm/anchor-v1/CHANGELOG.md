# Changelog

## Unreleased, 2026-12-23

`initialize_market` is open to any wallet. It takes a new first argument,
`market_id: u64`, and the market's address is now derived from `"market"`,
the base token's mint address, the quote token's mint address, the creator's
address and `market_id` as 8 little-endian bytes (it was `"market"` and the
two mint addresses). `Market` gains a `market_id: u64` field after
`operator`, so the account is 8 bytes longer, and every instruction
re-derives the market's address from the stored tokens, `operator` and
`market_id`. The vault addresses are still derived from the market's address.

This replaces the 2026-12-22 rule that only the program's upgrade authority
could create a market: the `program_data` account is gone from the account
list and the `NotUpgradeAuthority` error is removed (it was the last variant,
so the other error codes keep their numbers). That rule stopped the first
caller from taking a pair's only market. With the creator's address in the
seeds, each wallet has its own addresses for a pair, so there is no single
address to take, and the creator still becomes the market's operator.

Tests: `test_only_the_upgrade_authority_can_create_a_market` and the
`set_upgrade_authority` helper are removed. Added
`test_mallory_creating_a_market_does_not_stop_maria_creating_hers`,
`test_one_operator_can_create_two_markets_for_the_same_pair`,
`test_mallory_cannot_operate_marias_market` and
`test_creating_the_same_market_twice_fails`. 35 tests.

## Unreleased, 2026-12-22 (dependencies)

Remove the `spl-token` and `spl-associated-token-account` dependencies from the program's
`Cargo.toml`, as in the Anchor v2 copy. Nothing used them. A comment said they were there to turn
on `spl-token`'s `no-entrypoint` feature for the copy `anchor-spl` pulls in, but `anchor-spl` 1.2.1
does not depend on either crate, and the tests' `solana-kite` already turns that feature on for
its own copy. No change to the program or its tests.

## Unreleased, 2026-12-22

`initialize_market` requires `operator` to be the program's upgrade authority,
read from the program's `ProgramData` account (new `program_data` account,
second in the account list after `operator`; new error `NotUpgradeAuthority`,
appended after `InventoryNotEmpty` so existing error codes keep their
numbers). Before, any wallet could call it first for a token pair, become that
pair's operator and choose its spread and oracle feed, and nobody else could
open a market for the pair. `test_only_the_upgrade_authority_can_create_a_market`
has Mallory call first for a pair with no market, with a 99.99% spread: she is
refused, then the upgrade authority creates the market. The test harness
writes the operator's address into `ProgramData` with `set_upgrade_authority`.

## Unreleased, 2026-10-07

Add `close_market`. The market account and its two vaults had no close
handler, so the rent the operator paid for all three at `initialize_market`
could never be recovered. The new handler is signed by the operator, under the
same `has_one = operator` constraint as `withdraw_inventory`; it refuses with the new
`InventoryNotEmpty` while either vault holds tokens (the operator withdraws
first), closes both vaults with the market's own seeds, and closes the market
account through `close = operator`, so all three rents return to the operator.
Tested by `test_close_market_returns_all_three_rents` (rent back to the
lamport, all three accounts gone), `test_close_market_refuses_while_a_vault_holds_tokens`
(each vault on its own) and `test_close_market_rejects_non_operator`
(`ConstraintHasOne`).

Four refusals had no test. `test_swap_rejects_non_positive_price` (a zero and
a negative price), `test_swap_rejects_oracle_scale_mismatch` (a market pinned
at scale 6 against a feed at 8), `test_swap_rejects_oracle_data_too_short` (the
feed account cut to 56 bytes, still owned by the oracle program) and
`test_swap_rejects_amount_that_rounds_to_zero` (a 1-minor-unit USDC buy) now
assert `NonPositivePrice`, `OracleScaleMismatch`, `OracleDataTooShort` and
`AmountRoundsToZero`.

## Unreleased, 2026-10-05

The LiteSVM suite mints NVDAx with 8 decimals, its real count, and USDC with
6, so the two mints no longer share a decimal count (`NVDAX_DECIMALS`,
`ONE_NVDAX`, `USDC_DECIMALS`, `ONE_USDC`). The walkthrough amounts are the
same: 5 NVDAx (`FIVE_NVDAX`, now 500,000,000 minor units) costs 825.825 USDC
at the ask (`FIVE_NVDAX_AT_THE_ASK`) and sells for 824.175 at the bid
(`FIVE_NVDAX_AT_THE_BID`), 850.85 at $170 and 829.125 at a 50 bps spread, all
exact, because the ask and bid have three decimal places of a dollar and 5
is a whole number of NVDAx at any decimal count. Every refusal test asserts
its error code: `assert_fails_with` for the program's errors (slippage,
staleness, a pre-restart price, confidence, pause, zero amounts, inventory
bounds and parameter bounds) and the new `assert_fails_with_anchor_error`
for the `has_one = operator` constraint (`ConstraintHasOne`) that refuses an imposter
operator; `move_inventory_as` and `set_quote_as` return the transaction error
text for it. No program source changed: the quote math reads both mints'
decimals from the market and already rounds the ask up, the bid down and
both outputs down.

## 2026-10-04

Check which program owns the price feed. `initialize_market` records the
feed account's owning program on the new `Market.price_feed_program`, read
from the account's owner at that moment, beside the feed address and scale it
already pins. `read_oracle_price` takes that program and refuses a feed
account owned by any other with the new `PriceFeedNotFromOracle`, before it
decodes a byte, so `swap` no longer accepts any account laid out like a feed
as a price. Tested by `test_swap_rejects_price_feed_from_another_program`,
which swaps the feed for a byte-identical copy owned by an unrelated program
and then restores the owner. The `errors` module is public so the tests can
match `PropAmmError` codes, and the suite's `swap` and `try_new` return the
transaction error text.

## 2026-09-23

The mock oracle program is now `mock-price-feed` (library and program
`mock_price_feed`), with the same program ID, instructions and
account layout. The oracle network it was modeled on has shut down, so the
production path described in `state/oracle.rs` now reads a Pyth
`PriceUpdateV2` account, as `basics/pyth` does. No behavior changes.

## 2026-09-10

The `Market` account now owns both vaults and signs their outgoing transfers
with its own seeds, the way the escrow example's `offer` account does for its
vault. The separate dataless signing PDA at seeds `["authority", market]`,
the bump `Market` stored for it and its seed constant are gone, so
`initialize_market`, `swap` and `withdraw_inventory` each take one account
fewer. Tested by `test_market_owns_both_vaults`.

## 2026-09-08

Move to Anchor 1.2.0, LiteSVM 0.16.0 and solana-kite 0.5.0. No program source
changed. `test_swap_rejects_stale_price` used to warp to an absolute slot;
LiteSVM now starts its clock at a mainnet-like slot rather than zero, so that
warp moved time backwards and the price never went stale. It now warps
relative to the current slot, as the other tests already did.

## 2026-08-04

Reject oracle prices from before a cluster restart. A halt stops the slot
count but not the wall clock, so after a restart a feed can look fresh in
slots while its price is hours old; for a market maker that is a free option
for whoever trades first. `read_oracle_price` now also requires the feed's
slot to be after the `LastRestartSlot` sysvar's slot
(`PricePredatesRestart`). Tested by
`test_swap_rejects_price_from_before_a_restart`.

## 2026-07-11 (later)

Retuned the walkthrough trade to 5 NVDAx (825.825 USDC at the ask,
824.175 back at the bid, 1.65 round-trip spread) so the numbers match the
book's convention that every character starts with 1,000 USDC. Same math,
same gates; only the amounts changed.

## 2026-07-11

Initial version: an oracle-quoted proprietary AMM. One operator funds the
market's inventory and quotes both sides of it at the oracle price plus a
spread; anyone can swap against the quotes. Includes the `mock-price-feed`
oracle program for deterministic tests.
