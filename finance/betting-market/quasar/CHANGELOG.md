# Changelog

## 2026-12-18

### Changed

- Ported to Quasar 0.2.0 (rev `5d6adbb`), built with Rust 1.100.1. Instruction
  arguments are `#[derive(InstructionData)]` structs, PDAs are `Pda<..>` with
  `seeds(..)` constraints and stored bumps, and accounts are read with getters
  and written with setters. The program, its instructions, discriminators,
  account layouts and seeds are unchanged. It still takes Classic Token Program
  tokens only.
- **Wire change:** `initialize_event`'s `description` and `add_outcome`'s
  `label` are `ArrayString<200>` and `ArrayString<64>`: a `u32` length followed
  by all 200 or 64 bytes, whatever the text's length (0.1.0 sent a compact
  `String<N>` with only the text's bytes). Clients must send the full size.
  Account layouts are unchanged: the `Event` and `Outcome` accounts keep their
  fixed `[u8; N]` buffers and `u8` lengths.
- Mints and token accounts are `InterfaceAccount<Mint>` and
  `InterfaceAccount<TokenAccount>`, because Quasar 0.2.0's IDL build cannot
  describe the classic layout. `Program<Token>` keeps every call on the
  Classic Token Program.
- Token transfers and the vault's `InitializeAccount3` are raw CPIs in
  `src/instructions/shared.rs`, because `quasar-spl` 0.2.0 exposes neither
  `transfer_checked` nor a way to create a PDA token account with `init`.
  `initialize_event` creates the vault with `system::create` signed by its
  seeds, then initializes it.
- The Bet account's address is checked by a `seeds(bet.outcome(), bettor, ..)`
  constraint in place of the hand-written `verify_program_address` call.
- Framework error codes changed with Quasar 0.2.0: a wrong PDA is
  `ProgramError::InvalidSeeds`, and a failed `has_one` without a custom error is
  `HasOne` (3004). Every `has_one` against the admin still fails with
  `Unauthorized`, and the program's own errors keep their codes from 6000.
- The tests moved from `src/tests.rs` to `tests/betting_market.rs` on the
  `quasar-test` harness; all 14 keep their scenarios and assertions.

## 2026-12-22

- `initialize_config` can only be called by the program's upgrade authority (new error `NotUpgradeAuthority`). Before, anyone could call it, and the first wallet to call after deployment became the admin for good: Mallory could call it before the deployer, Maria, and then choose the winning outcome of every event. The handler reads the upgrade authority from the program's `ProgramData` account and requires it to be the signer. That wallet already controls the program's code, so this trusts nobody new. Tested by `only_the_upgrade_authority_can_create_the_config`. Breaking for clients: the instruction takes one new account, `program_data`, after `config`.

## [Unreleased] - 2026-10-05

### Changed

- `settle_event` rounds the fee up: `fee = ceil(losing_pool * fee_bps / 10_000)`,
  and `distributable_losing_pool` is the losing pool minus that fee, so the
  rounding on the fee goes the program's way as the rounding on each payout
  does. A losing pool that is an exact multiple of the fee rate pays the same
  fee as before; any other pays one minor unit more. In
  `close_event_pays_dust_to_fee_recipient_and_returns_rent` the 1% fee on the
  250 losing pool is 3, the winners share 247 (82 and 164), and the fee
  recipient ends with 4 after the dust. The Kani harness
  `proof_settlement_fee_and_split` proves the fee is that ceiling.

### Added

- `settle_and_cancel_reject_a_non_admin_signer`: `settle_event` and
  `cancel_event` from a non-admin both fail with `Unauthorized`, the event stays
  `Open`, and the admin then settles it.

## [Unreleased] - 2026-10-04

### Added

- Two admin handlers close what an event created, once it is `Settled` or
  `Cancelled` and every Bet account is closed. `close_outcome` closes one
  Outcome account and returns its rent to the admin. `close_event`, once every
  Outcome account is closed, pays whatever the vault still holds (the rounding
  dust a settlement's floored payouts leave; nothing after a cancellation) to
  the fee recipient's token account, closes the vault, and closes the Event
  account, returning both rents to the admin. Errors `EventNotFinished`,
  `BetsStillOpen` and `OutcomesStillOpen`, appended after `BettingStillOpen`.
  `close_outcome` takes discriminator 10 and `close_event` 11, leaving the
  existing ones in place.
- `Event.open_bets` counts the Bet accounts still open across every outcome:
  `place_bet` adds one when it creates a Bet account (a top-up reuses the
  account), and `claim_winnings`, `claim_refund` and `close_losing_bet` each
  subtract one. `Event.open_outcomes` counts the Outcome accounts still open:
  `add_outcome` adds one, `close_outcome` subtracts one. Both fields sit after
  `outcome_count`, so the Event account layout changes. `claim_winnings`,
  `claim_refund` and `close_losing_bet` now take the event as writable.
- Tests: `close_event_pays_dust_to_fee_recipient_and_returns_rent`,
  `close_event_refused_while_a_bet_is_open`,
  `close_event_refused_while_event_is_open` and
  `only_admin_can_close_outcomes_and_event`;
  `cancelled_event_refunds_the_exact_stake` refunds a second bettor and closes
  the cancelled event after its refunds.

### Changed

- `initialize_event_rejects_a_non_admin_signer` also sends `add_outcome` from
  a non-admin, and `full_lifecycle_settles_and_pays_the_winner` asserts
  `EventNotSettled` for a close before settlement, `BetWon` for closing the
  winning bet as a loser, and `NothingToClaim` for the loser's claim.

## [2026-10-03]

### Removed

- The per-wallet `User` index account (`seeds = [b"user", wallet]`), its
  `MAX_BETS_PER_USER` cap of 32 open positions, and the `TooManyBets` and
  `BetNotInUserIndex` errors. `place_bet`, `claim_winnings`, `claim_refund` and
  `close_losing_bet` no longer take a `user` account. A client lists a wallet's
  open bets with `getProgramAccounts` and a `memcmp` filter on `Bet.bettor` at
  offset 1, so a wallet can hold any number of open positions
  (`no_cap_on_open_bets_per_wallet`). Error codes after `ZeroAmount` move down by two.
- Outcome labels in the tests are invented film titles.

## [2026-09-22]

### Changed

- Events start as `Draft` and move to `Open` through a new admin handler,
  `open_betting`, which needs at least two outcomes (`NotEnoughOutcomes`).
  `add_outcome` works only on a draft (`EventNotDraft`, replacing
  `BettingAlreadyStarted`), and `place_bet` on a draft fails with
  `EventNotOpen`, so the outcome list is fixed before any bet can land.
- `initialize_event` takes `betting_closes_at` (after `event_id`, before the
  description), which must be in the future (`CloseTimeInPast`). `place_bet`
  requires `now < betting_closes_at` (`BettingClosed`) and `settle_event`
  requires `now >= betting_closes_at` (`BettingStillOpen`).
- `cancel_event` accepts a draft as well as an open event.
- `EventStatus` gains `Draft = 0`, shifting `Open`, `Settled`, and `Cancelled`
  to 1, 2, and 3 so they keep matching the Anchor build's borsh encoding.
  `open_betting` takes discriminator 9, leaving the existing ones in place.

## [2026-09-08]

### Changed

- Renamed `Config.fee_bps` to `Config.default_fee_bps` (and the matching
  `initialize_config` argument), mirroring the Anchor builds. The config's
  value is only a default copied into each new event's `fee_bps` at creation;
  settlement charges the event's copy, so the old name overstated what the
  config field did. Account layouts and instruction data encoding are
  unchanged. Also fixed the README's port-notes bullet, which mentioned a
  `side` field this program does not have (left over from the
  perpetual-futures port notes).

## [2026-07-22]

### Changed

- Migrated to Quasar 0.1.0 (`0.1.0-release` branch, rev `be60fca`): Quasar.toml
  rewritten to the 0.1.0 schema, `idl-build` feature and `lib` crate-type added,
  and tests rewritten from the direct QuasarSVM harness to `quasar-test`
  (`#[quasar_test]` fixtures, `crate::cpi` instruction builders, `Outcome`
  assertions). The `quasar-svm` git dev-dependency is gone; compute-unit
  assertions were dropped pending recalibration under 0.1.0. Program-source
  fixes for 0.1.0: `Seed` is now imported from `quasar_lang::cpi` in
  `instructions/shared.rs`, and the self-referential `Bet` PDA constraint
  (`Bet::seeds(&bet.outcome, ...)`) became
  `Bet::find_address(bet.outcome, *bettor.address(), &crate::ID)` — the same
  canonical-PDA check, expressed in a form 0.1.0's client codegen supports.

## 2026-07-07

Added this changelog. Changes prior to this date were tracked in git history only.
