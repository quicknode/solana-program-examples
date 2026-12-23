# Changelog

## Unreleased, 2026-12-23

### Changed

- Anyone can create a pool. `initialize_pool` takes a new first argument,
  `pool_id: u64`, and a pool's address is derived from
  `["pool", collateral_mint, oracle_feed, authority, pool_id]`, where
  `authority` is the wallet that signs `initialize_pool` and `pool_id` is
  encoded as 8 little-endian bytes. The seeds were
  `["pool", collateral_mint, oracle_feed]`, which allowed one pool per token
  and feed, and only the program's upgrade authority could create it. Two
  creators, or one creator with two ids, now get different pools for the same
  token and feed, so no creator can take the address another creator expects.
  Every instruction that takes a pool derives its address from the
  `authority` and `pool_id` the pool stores. The custody vault, LP mint and
  position seeds are unchanged. Pools created at the old addresses do not
  pass the new seed check.
- `initialize_pool` drops the `program_data` account and the upgrade
  authority check. `PerpError::NotUpgradeAuthority` (6024) is removed. It was
  the last variant, so every other error code is unchanged.
- `Pool` adds `pool_id: u64` after `authority`, which moves every later field
  by 8 bytes. `Pool.authority` is the pool's creator and never changes.
- `test_only_the_upgrade_authority_can_create_a_pool` is replaced by
  `test_two_creators_get_different_pools_for_the_same_token_and_feed`,
  `test_creator_cannot_take_another_creators_pool_address`,
  `test_one_creator_creates_a_second_pool_with_a_different_id`,
  `test_creating_the_same_pool_twice_fails` and
  `test_creator_of_one_pool_cannot_collect_another_pools_fees`.

## [Unreleased]

### Removed

- Remove the `spl-token` and `spl-associated-token-account` dependencies from the program's
  `Cargo.toml`, as in the Anchor v2 copy. Nothing used them. A comment said they were there to turn
  on `spl-token`'s `no-entrypoint` feature for the copy `anchor-spl` pulls in, but `anchor-spl` 1.2.1
  does not depend on either crate, and the tests' `solana-kite` already turns that feature on for
  its own copy. No change to the program or its tests.

### Fixed

- `initialize_pool` can only be called by the program's upgrade authority.
  Anyone could call it before. A pool's address comes from its collateral
  token and oracle feed, so there is one pool per pair, and the first caller
  fixed its fees, margins and authority for good. Any other caller now fails
  with `NotUpgradeAuthority`. Tested by
  `test_only_the_upgrade_authority_can_create_a_pool`.
- `liquidate_position` charges the close fee, and takes it from the remaining
  equity before the liquidator's fee and the trader's refund. A liquidation
  used to charge no close fee, so a trader could avoid it by liquidating
  their own position from a second wallet.
- LP share prices now include net funding accrued on open positions. Settling
  a position no longer adds all of its funding to the pool’s valuation at
  once. Withdrawals remain capped at available liquidity.
- The ordinary close nets funding against price profit or loss before
  applying the haircut. A net charge is still collected in full.

### Changed

- `initialize_pool` takes a new `program_data` account, the program's
  `ProgramData` account, after `custody_vault` and before `token_program`.
  Clients must pass it, and `authority` must be the program's upgrade
  authority.
- `Pool` adds `net_entry_funding`, the signed total of entry funding weights.
  Update decoders and reconstruct the total from open positions when
  migrating existing pools.
- When backing is insufficient, a winner with a positive net claim and a
  funding charge effectively pays only the backed fraction of that charge.
  This can leave less for LPs and later claimants. Fully backed payouts
  are unchanged.

## Unreleased, 2026-12-16

A trader could make their own position impossible to liquidate.
`liquidate_position` required `trader_collateral`, the account the position's
remaining equity is refunded to, to be the owner's associated token account.
That address is fixed and the trader controls the account at it: one
`SetAuthority` instruction hands it to another wallet, after which the
associated-token-account check fails for every caller and no other account can
pass it. The position could then never be liquidated, so the trader kept the
upside of a recovery while the liquidity providers carried a loss that grew
past the collateral. `trader_collateral` is now any token account of the
collateral mint owned by the position's owner, so a liquidator can create one
at a new address and the refund still reaches only the trader. Tested by
`test_liquidation_cannot_be_blocked_by_reassigning_the_refund_account`, which
fails on the old program, and
`test_liquidation_refund_must_go_to_the_position_owner`.

## Unreleased, 2026-10-05

Liquidity-provider shares are priced against the provider.
`traders_unrealized_pnl` floored both sides' marked value, so the long side
rounded traders' profit down and the short side rounded it up, and
`add_liquidity` or `remove_liquidity` could round a minor unit in the
provider's favour depending on the book. It now takes a `Rounding`, and
`liquidity_provider_aum` takes the direction of the valuation:
`add_liquidity` values the pool rounding up, so a deposit is minted no more
shares than it pays for, and `remove_liquidity` rounds it down, so a
withdrawal is paid no more than its shares are worth. `haircut_ratio` rounds
the traders' liability up, so a fraction of a minor unit can only lower `h`.
Tested by `test_add_liquidity_values_the_pool_rounding_up` (a 100,000 USDC
deposit against an open short marked half a minor unit in profit mints
100,000,000,000 shares, not 100,000,000,001) and
`test_remove_liquidity_values_the_pool_rounding_down` (a provider
withdrawing against an open long marked half a minor unit in profit is paid
99,999,998,999, not 99,999,999,000). No existing figure changes.

Profit/loss and funding round against the trader. `position_pnl` and
`position_funding` in `instructions/shared.rs` divided with truncation toward
zero, so a fractional loss was booked a minor unit small, and funding a trader
owed was charged a minor unit short. `position_pnl` now floors toward
negative infinity, and `position_funding` applies the side's sign first and
then rounds toward positive infinity, so funding the trader pays rounds up
and funding the trader receives rounds down. The walkthrough's figures are exact and unchanged.
Tested by `test_position_pnl_rounds_against_the_trader` and
`test_position_funding_rounds_against_the_trader`.
`test_fees_and_maintenance_requirement_round_up` now liquidates at
$85.10000005 instead of $85.10000004: the old price's loss of 744,999,998.15
minor units floors to 744,999,999, and the new one's 744,999,997.65 floors to
744,999,998, so the position is still liquidated at an equity of exactly
250,000,001.

Every fee rounds up. `basis_points_of` in `instructions/shared.rs` rounds its
result up to the next minor unit, so the open, close and liquidation fees and
the maintenance requirement a position is liquidated at each round in the
pool's favour: a fee is never a minor unit short, and a position is never a
minor unit too healthy to liquidate. The insurance fund's cut of a fee the
pool already holds is split by the new `basis_points_of_rounded_down`, and the
program takes the remainder, so the two still add up to the whole fee. The
walkthrough's figures are exact multiples and are unchanged. Tested by
`test_fees_and_maintenance_requirement_round_up`, which opens, closes and
liquidates a position one minor unit over $5,000 and checks the 5,000,001-unit
fees, the 2,500,000 / 2,500,001 insurance and program split, the liquidation
at an equity of exactly 250,000,001 and the 50,000,001 liquidation fee, and by
`test_basis_points_of_rounds_up_and_the_insurance_split_rounds_down` at the
boundaries.

Every refusal test asserts its error code. `test_open_rejects_zero_amounts`
asserts `ZeroAmount`, `test_open_long_slippage_guard` `SlippageExceeded`,
`test_stale_price_rejected` `StalePrice`,
`test_open_rejects_price_from_before_a_restart` `PricePredatesRestart`,
`test_wide_oracle_confidence_rejected` `OracleConfidenceTooWide`,
`test_healthy_position_cannot_be_liquidated` `PositionHealthy`, the second
sweep in `test_collect_fees` `NothingToClaim`, and
`test_collect_fees_requires_authority` Anchor's `ConstraintHasOne` (2001), the code of the
constraint that binds `authority` to the pool, through the new
`assert_fails_with_anchor_error`.
`test_initialize_pool_rejects_close_fee_at_or_above_maintenance_margin` runs
a close fee of 600 and of 500 basis points against a 500 maintenance margin,
both refused with `InvalidParameter`, and 499, accepted.

## 2026-10-04

Check which program owns the price feed. `initialize_pool` records the feed
account's owning program on the new `Pool.price_feed_program`, read from the
account's owner at that moment, beside the feed address and scale it already
pins. `read_oracle_price` takes that program and refuses a feed account owned
by any other with the new `PriceFeedNotFromOracle`, before it decodes a byte,
so no handler accepts any account laid out like a feed as a price. Tested by
`test_open_rejects_price_feed_from_another_program`, which swaps the feed for
a byte-identical copy owned by an unrelated program and then restores the
owner; `test_initialize_pool` checks the recorded program.

`test_funding_charged_to_long` asserts the exact funding paid, `size * rate *
seconds / FUNDING_PRECISION`, rather than that some was paid, and
`test_first_deposit_below_minimum_fails` asserts `DepositTooSmall` by code one
minor unit under the withheld minimum and a single share minted one over it.

## 2026-10-01

Replace the leverage cap with an initial margin. `max_leverage` on
`PoolParameters` and `Pool` is now `initial_margin_bps`, the net collateral a
position must post to open, in basis points of its size (1,000 is 10x).
`initialize_pool` requires `maintenance_margin_bps < initial_margin_bps <=
10_000`, refusing an initial margin at or below the maintenance margin with the
new `InitialMarginNotAboveMaintenance` and one above 10,000 with
`InvalidParameter`; `MAX_LEVERAGE_CEILING` is removed. `open_position` checks
`net_collateral * 10_000 >= size * initial_margin_bps` and fails with
`InitialMarginNotMet`, which takes `LeverageTooHigh`'s place and its error code
(6004). Its separate check that a new position starts above the maintenance
margin is removed, because the initial margin implies it; `PositionNotHealthy`
remains for `close_position`.

Add a price band around a program-maintained average price. A fresh, confident
oracle print could still be wrong, and every handler traded at it. The pool now
keeps `average_price`, a time-weighted moving average of the oracle price,
`last_oracle_price`, the price at the most recent oracle read, and
`average_price_timestamp`. `initialize_pool` seeds the average and
`last_oracle_price` from the oracle. Every handler that reads the oracle credits
the seconds since the previous read to the price that read saw,
`average += (last_oracle_price - average) * min(elapsed,
PRICE_AVERAGE_WINDOW_SECONDS) / PRICE_AVERAGE_WINDOW_SECONDS`, with the new
constant at 600 seconds, and then records the price it read as
`last_oracle_price`. The price read now only counts from now, so a pool left
idle for a window or more cannot have its average set by one read of a
manipulated price: that price moves the average only if the oracle still shows
it at a later read, weighted by the seconds between the two reads.
`open_position`, `close_position`, `add_liquidity` and `remove_liquidity` refuse
a price outside `|price - average_price| * 10_000 <= average_price *
max_price_deviation_bps` with the new `PriceOutsideBand`, checked against the
stored average before anything is folded in. `liquidate_position` folds and
records without the check. The new permissionless `update_price_average`
handler folds and records too, also without the check, so keepers calling it
repeatedly as time passes can walk the average to a genuine move. `max_price_deviation_bps` is a new
`PoolParameters` field, which `initialize_pool` requires to be above zero and
below 10,000 with the new `InvalidPriceDeviation`. `shared.rs` has
`refresh_price_and_funding_within_band` for the four band-checked handlers
beside `refresh_price_and_funding` for the other two. The `errors` module is
public so the tests can match `PerpError` codes.

Tested by `test_open_rejects_position_below_initial_margin` (formerly
`test_open_rejects_excess_leverage`, now checking both sides of the boundary),
`test_initialize_pool_rejects_initial_margin_at_or_below_maintenance`,
`test_initialize_pool_rejects_price_deviation_outside_range`,
`test_open_rejected_when_oracle_jumps_outside_band`,
`test_close_rejected_when_oracle_jumps_outside_band`,
`test_liquidity_changes_rejected_when_oracle_jumps_outside_band`,
`test_liquidation_runs_outside_band`,
`test_price_average_catches_up_after_genuine_move`,
`test_single_update_moves_average_by_elapsed_fraction` and
`test_one_manipulated_read_after_idle_does_not_move_average`. The default test market
uses a 1,000 basis point initial margin and a 2,000 basis point band;
`test_profit_runs_uncapped_when_backed` triples the price, far outside the
band, so it now calls `update_price_average` to record the new price, lets a
full window pass, and calls it again before closing.

Replace reserved liquidity with the haircut risk model from
[Percolator](https://github.com/aeyakovenko/percolator): trader collateral is
senior, and trader profit is junior, paid only as far as the pool can back it.
`Pool.reserved_liquidity` is removed, and with it `open_position`'s
`reserved + size <= liquidity` check, which failed with `InsufficientLiquidity`,
and `close_position`'s cap on profit at the position's size. A position opens
whatever the pool's liquidity, and profit has no cap. `close_position` computes
the haircut ratio `h = min(1, (liquidity + insurance_fund) /
max(0, traders' aggregate unrealized profit, closing position's profit))` from
the per-side accumulators, before the closing position leaves them, and pays a
winning position `profit * h / HAIRCUT_PRECISION`, rounded down, with the new
constant at 10^9, so every winner closing at the same moment is paid the same
fraction; a loss settles in full. A winner who closes while open losers still
offset them is paid at most the pool's backing rather than refused, and every
other winner's fraction is unchanged. The profit is paid from `liquidity` first
and from the insurance fund for the rest; `PoolInsolvent` remains as a
defensive check.
`remove_liquidity` caps a withdrawal at `liquidity` rather than `liquidity -
reserved_liquidity`, still failing with `InsufficientLiquidity`, whose message
now says the withdrawal is larger than the pool's liquidity. `shared.rs` has
the new `haircut_ratio` and `apply_haircut`.

Add an insurance fund. `Pool.insurance_fund` is new, and so is
`PoolParameters.insurance_fee_bps`, which `initialize_pool` requires to be below
10,000 or fails with `InvalidParameter`. That fraction of every open and close
fee goes to the fund, rounded down, and the rest to `program_fees`, through the
new `split_fee` and `credit_fee` in `shared.rs`. `liquidate_position` takes a
position's deficit, its loss beyond its collateral, from the fund first and
credits what the fund pays to `liquidity`; the providers bear the rest. The
liquidation fee is still paid only out of the position's remaining equity: the
part the equity cannot cover is forgiven, as in Percolator, and neither the
insurance fund nor `liquidity` pays it. The vault holds `liquidity +
total_collateral + program_fees + insurance_fund`, plus any tokens sent to it
directly.

Add a profit warm-up. `PoolParameters.profit_warmup_slots` and
`Position.entry_slot`, which `open_position` sets to the current slot, are new.
`close_position` refuses to pay a profit before slot `entry_slot +
profit_warmup_slots` with the new `ProfitNotMatured` (6022). A losing position
closes at any time, and liquidation is not delayed.

Tested by `test_open_allowed_without_full_backing`,
`test_profit_runs_uncapped_when_backed`,
`test_haircut_scales_profit_when_pool_stressed`,
`test_insurance_pays_profit_beyond_liquidity`,
`test_winner_offset_by_open_loser_is_paid_not_refused`,
`test_remove_liquidity_capped_at_liquidity`,
`test_profit_blocked_before_maturation`,
`test_profit_realized_after_maturation`, `test_loss_not_gated_by_maturation`,
`test_insurance_fund_funded_by_fees`, `test_insurance_absorbs_bankruptcy_deficit`,
`test_liquidation_of_bankrupt_position_charges_insurance_before_liquidity` and
`test_initialize_pool_rejects_insurance_fee_at_or_above_full_fee`. They replace
`test_open_rejects_when_pool_cannot_back_it`,
`test_profit_capped_at_reserved_notional` and
`test_remove_liquidity_blocked_by_reserved`. The default test market pays half
of each fee into the insurance fund and has a 10-slot warm-up, so the tests that
close at a profit first let the warm-up pass, and `test_open_long_updates_pool`
checks the fee split.

## 2026-09-30

Remove `set_funding_rate`. The pool's authority could change the funding rate at
any time, with no upper bound. The lighter side of open interest is paid funding
out of `liquidity`, so the authority could hold a small position on that side
from any wallet, raise the rate, and close it to take the liquidity providers'
deposits. The rate is now fixed by `initialize_pool`, which refuses a rate above
`MAX_FUNDING_RATE_PER_SECOND` (277, just under 0.1% of a position's size per
hour) with `InvalidParameter`.

Tested by `test_initialize_pool_rejects_funding_rate_above_the_maximum` and
`test_operator_on_the_lighter_side_earns_only_the_fixed_rate`.
`test_set_funding_rate_settles_at_the_old_rate_first` and
`test_only_authority_can_set_funding_rate` are removed with the handler.

## 2026-09-23

The mock oracle program is now `mock-price-feed` (library and program
`mock_price_feed`), with the same program ID, instructions and
account layout. The oracle network it was modeled on has shut down, so the
production path described in `state/oracle.rs` now reads a Pyth
`PriceUpdateV2` account, as `basics/pyth` does. No behavior changes.

## 2026-09-22

Accrue funding by the wall clock instead of by slots. The rate was quoted per
slot, so what a position cost per hour moved with the cluster's slot time, and
the reduction to 200 ms slots doubled it. `Pool::funding_rate_per_slot` is now
`funding_rate_per_second`, and `last_funding_slot` is now
`last_funding_timestamp`, the Clock's `unix_timestamp` at the last accrual; the
same rename applies to `PoolParameters` and `set_funding_rate`'s argument. A
timestamp at or before the stored one accrues nothing. Tested by
`test_funding_follows_seconds_not_slots`, with
`test_set_funding_rate_settles_at_the_old_rate_first`,
`test_funding_charged_to_long` and
`test_inflating_liquidity_through_own_trades_does_not_pay` now counting
seconds.

`add_liquidity` and `remove_liquidity` now divide by the share supply plus
`MINIMUM_LIQUIDITY`, so the 1,000 shares withheld from the first deposit
belong to nobody and their slice of the pool stays locked. Before, both divided
by the bare supply, the withheld value was shared among the holders, and a
provider who was also the only trader could pay funding into `liquidity` to
inflate their single share and take part of the next deposit. A pool whose
providers have all left now prices the next deposit against the locked slice
rather than bootstrapping it. A sole provider's round trip returns the deposit
less the 1,000 minimum, and a new test runs the funding-based inflation attack.

## 2026-09-10

Remove the separate dataless signing PDA (seeds `["authority", pool]`) that
owned the vault and the LP mint, and the bump field on `Pool` that recorded it.
The pool account is already a PDA, so it is now the custody vault's owner and
the LP mint's authority itself, and signs vault transfers and mint/burn CPIs
with its own seeds, `["pool", collateral_mint, oracle_feed, bump]`: the pattern
the escrow example uses for its vault and the vault-strategy example uses for
its share mint. `initialize_pool`, `add_liquidity`, `remove_liquidity`,
`close_position`, `liquidate_position` and `collect_fees` each take one account
fewer. The admin signer stored on `Pool` as `authority` (the pool operator) is
unchanged. `test_initialize_pool` now also checks that the vault's owner and the
mint's authority are the pool.

## 2026-09-08

Move to Anchor 1.2.0, LiteSVM 0.16.0 and solana-kite 0.5.0. No program source
changed. Two tests (`test_stale_price_rejected`,
`test_funding_charged_to_long`) used to warp to an absolute slot; LiteSVM now
starts its clock at a mainnet-like slot rather than zero, so those warps moved
time backwards and the price never went stale and no funding accrued. They now
warp relative to the current slot, as the other tests already did.

## 2026-08-14

Add `set_funding_rate`, so the pool operator can retune `funding_rate_per_slot`
after the pool is created. The rate is quoted per slot, so what a position costs
per hour depends on the cluster's slot time as well as on the rate; Solana lowers
the slot time over time, and a pool created before a reduction charges the
heavier side more per hour than it was set up to. The handler advances the
funding index at the old rate before storing the new one, so slots already
elapsed are charged at the rate that was in force for them. Tested by
`test_set_funding_rate_settles_at_the_old_rate_first` and
`test_only_authority_can_set_funding_rate`.

Also drop the "at 400ms/slot" gloss from the price-staleness constant: the
window is counted in slots on purpose, and what it comes to in seconds follows
the cluster.

## 2026-08-04

Reject oracle prices from before a cluster restart. A halt stops the slot
count but not the wall clock, so after a restart a feed can look fresh in
slots while its price is hours old; with leverage that error is amplified
market-wide. `read_oracle_price` now also requires the feed's slot to be
after the `LastRestartSlot` sysvar's slot (`PricePredatesRestart`). Tested
by `test_open_rejects_price_from_before_a_restart`.

## 2026-07-07

Added this changelog. Changes prior to this date were tracked in git history only.
