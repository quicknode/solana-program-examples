# Changelog

## 2026-12-18

### Changed

- Ported the program to Quasar 0.2.0 (rev `1515a67`). Instructions,
  discriminators, account order, account layouts, seeds, custom error codes
  and the program ID are unchanged, and each instruction's data has the same
  bytes. The tests moved to `tests/lending.rs` and run on `quasar-test`. The
  clock-warp scenarios that used `quasar-svm` now set `quasar-test`'s
  runtime sysvars directly.
- The program reads quasar-lang's built-in `LastRestartSlot` sysvar and no
  longer declares its own (`src/last_restart.rs` is gone): Quasar seals
  `SysvarData`, so a program cannot implement it for its own type. The
  sysvar's address and 8-byte layout are the same, so restart handling is
  unchanged.
- Clients now pass every account, PDAs included, in field order: the 0.2.0
  generated client derives none of them.
- `LendingMarket` and `Obligation` store an `owner` field, which Quasar
  0.2.0's `has_one(owner)` would compare against the program that owns the
  account. The market and obligation owners are now checked with
  `check(..)` against the stored field, failing with `HasOne` (3004).
  `only_the_market_owner_sets_prices` is new and shows a stranger cannot
  publish a market's prices.
- A wrong market, reserve, vault, share mint, price feed or obligation
  address now fails with Quasar's `InvalidSeeds` rather than `InvalidPda`
  (`non_owner_cannot_close_obligation`).
- The liquidity vaults, share mints and obligation collateral vaults are
  created by hand at their PDAs, since 0.2.0's `init(..)` with `token(..)` or
  `mint(..)` takes no seeds. A later deposit checks an existing collateral
  vault's mint and authority (`Mint` 3100 and `Authority` 3101 from
  quasar-spl). Creating any of them tops up an address that already holds
  lamports instead of failing.
- Quasar 0.2.0 refuses any account passed twice in one instruction, with
  `DuplicateAccount` (3000), so `borrow_from_the_collateral_reserve_is_refused`
  now fails there, before the handler. It asserts the same outcome.

## Unreleased (2026-12-16)

`borrow_from_the_collateral_reserve_is_refused` checks that an obligation
cannot borrow from the reserve it posted as collateral: the borrow names one
account as both `collateral_reserve` and `borrow_reserve`, the transaction
fails, and no tokens move. The program is unchanged. The Anchor versions
allowed that position, and the Anchor v2 version could not liquidate it; they
now refuse it with `ReserveIsBothCollateralAndBorrow`.

## Unreleased (2026-11-10)

`inflating_shares_through_own_borrow_does_not_pay` now runs its attack. The
borrow reserve used the default 10% reserve factor, which rounds its fee up, so
the program took the attacker's one minor unit of interest as its fee: the share
price never rose, the ratchet loop never moved it, and the test's assertions
held without the attack happening. The borrow reserve now has a zero reserve
factor, the attacker's best case, and the test asserts that the share price
rises after the borrow and again after the round trips. With a 10% reserve
factor the new assertion fails.

## [Unreleased] (2026-10-07)

### Changed

- Round interest against the borrower. Every debt is `borrowed_principal`
  times `borrow_accumulation_factor`, and the debt itself was already ceiled,
  but the arithmetic that grows the factor floored at every step, each time in
  the borrower's favor. Five divisions now round up with `mul_div_ceil`:
  `utilization_bps` (its only use is the borrow rate), both segments of the
  kinked-curve interpolation in `borrow_rate_per_second`, the conversion of
  that APR to a per-second rate, and the factor update in `accrue_factor`. The
  rate still stays within `[min, max]` and utilization within 10,000 bps.
  Suppliers are not overpaid by it: the reserve counts its debt as
  `borrowed_principal` times the same factor, ceiled once, which is never more
  than the sum of the borrowers' individually ceiled debts, so the pool's
  assets never include interest no borrower owes; redemptions still floor and
  the program fee still rounds up. Tested by
  `accumulation_factor_rounds_up_against_the_borrower`, which runs a second
  accrual from a factor no longer at 1.0, checks that flooring would have
  given a smaller utilization, APR, rate and factor, and asserts the program's
  factor is the ceiled one. The test helper `factor_after` now rounds up too.

## [Unreleased] (2026-10-05)

### Changed

- Cap the borrow rate and keep the liquidation bonus payable.
  `validate_config` now refuses any of `min_borrow_rate_bps`,
  `optimal_borrow_rate_bps` or `max_borrow_rate_bps` above the new
  `BORROW_RATE_CEILING_BPS` (30,000 bps, 300% a year) with the new
  `BorrowRateAboveCeiling` error, so `initialize_reserve` can no longer set a
  curve up to the 655% a year a bare u16 allows. It also refuses a config
  where `liquidation_threshold_bps * (10_000 + liquidation_bonus_bps)` exceeds
  `10_000 * 10_000` with the new `LiquidationBonusUnpayable` error, so a
  liquidation at the threshold can always pay its bonus out of the
  collateral. This port has no `update_reserve_config`, so the Anchor
  versions' ratchet on `liquidation_threshold_bps` has nothing to guard here.
  Tested by `rejects_borrow_rate_above_ceiling_at_initialize` (each rate field
  alone above the ceiling), `accepts_borrow_rate_at_ceiling`,
  `rejects_unpayable_liquidation_bonus_at_initialize` and
  `accepts_liquidation_bonus_at_the_bound`.
- Close the collateral vault when its last share leaves. A withdrawal or a
  liquidation that takes the last deposited share now also closes the
  obligation's share vault, whose rent the obligation's owner paid in
  `deposit_obligation_collateral` (`init(idempotent)` recreates it on a later
  deposit). The vault's whole balance moves out first, to the owner on a
  withdrawal and to the liquidator on a liquidation, so share tokens donated
  straight to the vault cannot keep it open or make the withdrawal fail. A
  withdrawal closes the vault to the owner. A liquidation closes it into the
  obligation account, and `close_obligation` returns that rent to the owner
  with the obligation's own; `liquidate_obligation`'s accounts are
  unchanged. Tested by `full_withdraw_closes_the_vault_and_returns_its_rent`,
  `partial_withdraw_keeps_the_vault_open`,
  `redeposit_after_full_withdraw_recreates_the_vault`,
  `donated_shares_cannot_keep_the_vault_open`,
  `seizing_all_collateral_closes_the_vault_into_the_obligation`,
  `seizing_all_collateral_sweeps_donated_shares_to_the_liquidator`,
  `partial_liquidation_keeps_the_vault_open`,
  `close_obligation_after_full_liquidation_returns_both_rents_to_the_owner`,
  `close_obligation_refused_while_debt_remains_after_full_liquidation`,
  `redeposit_after_full_liquidation_recreates_the_vault`,
  `owner_can_liquidate_their_own_obligation` and
  `owner_can_liquidate_their_own_obligation_to_empty`;
  `debt_free_withdraw_needs_no_price` now asserts the vault is gone.
- A debt-free borrower can always withdraw. `withdraw_obligation_collateral`
  valued the remaining collateral at the feed's price on every call, so a
  borrower with no debt could not take their collateral out while the feed
  was stale or silent. Now the handler reads no price and runs no health
  check when `borrowed_principal` is zero (repaying the last unit zeroes it);
  the collateral price account is still checked to be the collateral
  reserve's own, but its value is not read, and the borrow reserve and borrow
  price accounts are ignored. Every check stays for an obligation with debt.
  Tested by `debt_free_withdraw_needs_no_price`, which lets the price go
  stale and withdraws the whole deposit,
  `debt_free_withdraw_ignores_the_borrow_accounts`, which passes an unrelated
  borrow reserve and feed and has the same accounts refused
  (`WrongReserve`) once there is debt,
  `withdraw_after_full_repay_needs_no_price`, and
  `withdraw_with_debt_is_refused_while_the_price_is_stale`, which asserts the
  existing `StalePrice` refusal.
- The program fee on accrued interest rounds up. `accrue` computes the reserve
  factor's cut of each accrual with `mul_div_ceil`, so when the cut is not
  whole the extra unit goes to the market owner, and the suppliers take the
  remainder; fee and remainder sum to the interest and never exceed it. A fee
  is the program's cut and rounds against the user, as every fee in these
  programs does. The Kani crate gains
  `proof_program_fee_rounds_up_within_interest`, which checks the fee never
  exceeds the interest for any reserve factor up to 100%.
- `first_deposit_must_exceed_the_minimum`, `borrow_up_to_ltv_succeeds_and_beyond_fails`
  and `unhealthy_position_is_liquidated_and_healthy_is_rejected` assert the
  error each refusal raises (`DepositTooSmall`, `BorrowTooLarge`,
  `ObligationHealthy`), so every refusal test in the suite names its error code.

### Added

- `close_obligation` (discriminator 12): closes an obligation with no deposited
  shares and no borrowed principal, returning its rent to the owner through
  `close(dest = owner)`; `has_one(owner)` and the owner-seeded address refuse
  anyone else, and the new `ObligationNotEmpty` error refuses one that still
  holds collateral or debt. Tested by `close_obligation_returns_rent_to_owner`
  (rent back to the lamport, account gone),
  `close_obligation_with_collateral_is_refused`,
  `close_obligation_with_debt_is_refused` and `non_owner_cannot_close_obligation`
  (which asserts `InvalidPda`, the framework's refusal of an obligation whose
  address was not derived from the signer).
- `program_fee_rounds_up_and_suppliers_take_the_remainder` accrues one second
  of interest on a 500-unit borrow (3 units) through `collect_program_fees`
  and checks the owner receives 1 and the suppliers' pool grows by 2.

## [Unreleased] (2026-10-04)

### Changed

- Refuse a price the oracle itself is unsure of. `PriceFeed` gains a
  `confidence` field, the publisher's confidence band in the mantissa's units
  (Pyth's `price_message.conf`), which `set_price` now takes as a third
  argument. `Reserve` gains `max_confidence_bps`, the widest band, as a
  fraction of the price, the reserve will value against, which
  `initialize_reserve` takes as its last config argument; `validate_config`
  rejects a limit above 10,000 or of zero, since a zero limit would refuse
  every live price and freeze every obligation holding the asset.
  `price_scaled` now takes the reserve's limit and fails with the new
  `OracleConfidenceTooWide` when
  `confidence × 10,000 > price × max_confidence_bps`, computed in `u128` with
  checked arithmetic, so `borrow_obligation_liquidity`,
  `withdraw_obligation_collateral` and `liquidate_obligation` all refuse the
  price. Tested by
  `borrow_against_collateral_priced_with_a_wide_band_is_rejected`,
  `borrow_of_a_token_priced_with_a_wide_band_is_rejected`,
  `confidence_band_at_the_limit_passes_and_one_unit_over_fails`,
  `rejects_confidence_limit_wider_than_the_price` and
  `rejects_zero_confidence_limit`. The test harness's `set_price` publishes a
  0.1% band; `set_price_with_confidence` takes one.

### Added

- `deposit_redeem_round_trip_creates_no_value` runs fifty deposit-and-redeem
  round trips of 777,777,777 units against a reserve whose exchange rate
  interest has moved off one-to-one, and asserts after each that the supplier
  holds no more than they started with.

## [2026-09-23]

### Changed

- Documentation only: the price feed's production path now points at a Pyth
  price feed, since the oracle network it was modeled on has shut down.

### Fixed

- Lock a minimum number of reserve shares. The first deposit now mints
  `deposit - MINIMUM_SHARES` (1,000) shares, and deposit, redeem, collateral
  valuation, collateral withdrawal and liquidation all divide by the share
  supply plus that minimum (`math::total_shares`). The withheld shares belong
  to nobody, so their slice of the pool stays locked. A first deposit of
  `MINIMUM_SHARES` or less fails with `DepositTooSmall`, and a reserve whose
  suppliers have all left prices the next deposit against the locked slice.
  Recording `available_liquidity` stopped a vault donation, but total liquidity
  also counts interest owed on borrows, and a lone supplier who borrowed from
  their own reserve could raise their single share's value with that interest
  and then with rounding, until a later deposit rounded down in their favor.
  `inflating_shares_through_own_borrow_does_not_pay` runs that attack. Also
  tested by `first_deposit_withholds_the_minimum` and
  `first_deposit_must_exceed_the_minimum`; the test harnesses now open each
  reserve with a deposit from the market owner.

## [2026-09-22]

### Changed

- Accrue interest by the wall clock instead of by slots. The reserve's
  `slots_per_year` field was a guess at the cluster's slot length, and the
  test default of 78,840,000 (a 400 ms slot) charged twice the advertised APR
  once the network moved to 200 ms slots. Interest now accrues for the seconds
  between the Clock's `unix_timestamp` and the new
  `Reserve::last_accrual_timestamp`, at the APR divided by `SECONDS_PER_YEAR`;
  `slots_per_year` is gone from `Reserve` and from `initialize_reserve`'s
  arguments, and `borrow_rate_per_slot` is now `borrow_rate_per_second`. A
  timestamp at or before the stored one accrues nothing. `last_update_slot`
  stays, as the record of the last accrual's slot. Tested by
  `interest_accrues_by_seconds_not_slots` and
  `a_timestamp_behind_the_last_accrual_charges_nothing`, which replace
  `retuning_slots_per_year_rescales_accrual`. The low-level test module that
  moves the slot and the timestamp independently is now `clock_warp` (was
  `slot_warp`).

### Removed

- `update_slots_per_year` (discriminator 12). The field it retuned is gone.
  Discriminators are declared explicitly, so every other instruction keeps its
  number.

## [2026-08-14]

### Added

- `update_slots_per_year` (discriminator 12, owner-only): retunes a reserve to
  the cluster's current slot time. It accrues at the old figure before storing
  the new one, so slots already elapsed are charged at the rate that was in
  force for them. Every other config value is a policy choice the owner makes;
  this one tracks a protocol parameter that changes without asking, which is why
  it gets its own handler.

### Changed

- `Reserve` carries `slots_per_year`, and `initialize_reserve` takes it as a
  parameter. Converting an APR into a per-slot rate needs a slots-per-year
  divisor, and that divisor is the cluster's slot time in disguise; it was a
  `SLOTS_PER_YEAR` constant fixed at a 400ms slot, so a protocol change to the
  slot time would have raised the wall-clock rate every borrower pays with no
  code change. `validate_config` rejects zero. Tested by
  `retuning_slots_per_year_rescales_accrual`.

## [2026-08-04]

### Changed

- Reject oracle prices from before a cluster restart: `price_scaled` requires
  the feed's slot to be after the `LastRestartSlot` sysvar's slot
  (`PricePredatesRestart`). quasar-lang has no LastRestartSlot sysvar, so
  `src/last_restart.rs` declares the layout and reads it via
  `sol_get_sysvar`. Tested by
  `borrow_with_price_from_before_a_restart_is_rejected`.
- Pinned `zeropod = "=0.3.3"`: zeropod 0.3.4 moved to wincode 0.5 while
  quasar-lang's pinned rev stays on wincode 0.4, so a fresh resolve failed
  every Pod* trait bound.

## [2026-07-22]

### Changed

- Migrated to Quasar 0.1.0 (`0.1.0-release` branch, rev `be60fca`): Quasar.toml
  rewritten to the 0.1.0 schema, `idl-build` feature and `lib` crate-type added,
  and most tests rewritten from the direct QuasarSVM harness to `quasar-test`
  (`#[quasar_test]` fixtures, `crate::cpi` instruction builders, `Outcome`
  assertions). Compute-unit assertions were dropped pending recalibration
  under 0.1.0. Program-source fixes for 0.1.0: `Seed` is now imported from
  `quasar_lang::cpi`, and the removed `quasar_spl::initialize_account3` /
  `initialize_mint2` free functions became `TokenCpi` trait method calls on
  `token_program`. The two slot-warp scenarios
  (`interest_accrues_and_lifts_share_value`,
  `protocol_fees_accrue_and_owner_can_collect`) keep a direct
  `quasar-svm = "=0.1.0"` (crates.io) dev-dependency: interest accrual is
  computed from `Clock::get()?.slot`, and quasar-test exposes no slot warp
  (`warp_to_timestamp` only sets `unix_timestamp`), so they drive
  `QuasarSvm` + `sysvars.warp_to_slot` directly, loading the compiled `.so`
  at runtime.

## 0.1.0

Initial Quasar port of the Kamino/Solend-style borrow/lend program.

- Lending market, per-asset reserves with a program-owned liquidity vault and a
  share-token mint, and isolated single-collateral / single-borrow obligations.
- Share-token deposit accounting with an exchange rate driven by accrued interest.
- Utilization-based kinked interest-rate curve compounded through a cumulative
  borrow-rate index, accrued inline per instruction.
- Oracle-priced health with loan-to-value and liquidation-threshold limits, and
  close-factor-capped liquidation with a seize bonus.
- Mantissa-and-exponent price feed with a `set_price` test writer.
- quasar-svm integration tests covering supply/redeem, borrow/repay, interest
  accrual, and liquidation (including the healthy-rejection path).
- Price feed PDAs are seeded by their authority, so no signer can write or
  pre-claim a feed another authority's reserves trust.
- Liquidation reads the close factor from the borrow reserve, and rejects
  repayments whose seizure would exceed posted collateral
  (`LiquidationTooLarge`).
- Reserve factor: the protocol keeps `reserve_factor_bps` of accrued interest
  as fees the market owner withdraws with `collect_protocol_fees`.
- LendingMarket is seeded by a `market_id` index (`["lending_market", market_id]`),
  not by any individual; one owner can run several independent markets.
- Price feeds are seeded `["price_feed", market, mint]` (scoped to a market, not
  to an individual); only the market owner may write one.
