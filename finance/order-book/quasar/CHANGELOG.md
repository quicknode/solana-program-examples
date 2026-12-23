# Changelog

## 2026-12-23

- Anyone can create a market. `initialize_market` takes a new last argument, `market_id: u64`, and the market's address is derived from `["market", base token, quote token, creator, market_id as 8 little-endian bytes]` instead of `["market", base token, quote token]`. Two creators, or one creator with two ids, get different markets for the same pair, so nobody can take the address another creator expects. The creator is stored as the market's `authority`, as before, and the `Market` account gains a `market_id` field before `bump` (the account is 8 bytes larger). The upgrade authority requirement added on 2026-12-22 is removed: the `program_data` account is gone from the instruction and the `NotUpgradeAuthority` error is gone from the error enum (it was the last variant, so the other codes keep their numbers). Clients must pass `market_id` and derive the market's address with the new seeds; the vault, `MarketUser` and `Order` addresses are still derived from the market's address in the same way. Market accounts created before this change cannot sign for their vaults under the new seeds. The `program_data` account sat after `fee_vault` and before `rent`. Tests: `only_the_upgrade_authority_can_create_a_market` is replaced by `each_creator_gets_their_own_market_for_a_pair`, `one_creator_can_create_two_markets_for_a_pair`, `creating_the_same_market_twice_fails` and `creator_of_one_market_is_not_the_authority_of_another`.

## 2026-12-18

### Changed

- Migrated to Quasar 0.2.0 (`0.2.0-release` branch, rev `1515a67`), which builds SBPFv3 with Solana CLI
  4.x and Rust 1.100. Instructions, discriminators, account order, account layouts, seeds, error codes and
  the program ID are unchanged; each instruction's arguments are now an instruction-data struct
  (`InitializeMarketArgs`, `PlaceOrderArgs`) with the same bytes on the wire.
- `cancel_order` and `close_order` find the order's PDA from the order's stored `order_id`, so a client
  passes only the order's address (the 0.1.0 client also took the id as a seed argument).
- Quasar 0.2.0 refuses an account that appears twice in one instruction. `place_order` can therefore cross
  at most one resting order per maker (each maker's `MarketUser` would appear once per pair), and a taker
  cannot cross their own resting order (their `MarketUser` is already the instruction's `market_user`).
  0.1.0 accepted both.
- `initialize_market` creates the three vaults by hand at their PDAs (`system::create`, then a hand-built
  `InitializeAccount3`), because Quasar 0.2.0's `token(..)` init cannot create a token account at a PDA.
  `system::create` tops up an address that already holds lamports, where 0.1.0's `init` failed.
- Framework errors are 0.2.0's: a wrong PDA is `InvalidSeeds`, and `has_one` errors keep this program's
  own codes.
- The mints and token accounts are `InterfaceAccount`s (Quasar 0.2.0's IDL build cannot describe the
  classic layouts' `COption` fields); `Program<Token>` still limits every call to classic SPL Token.
- Tests moved from `src/tests.rs` to `tests/order_book.rs` on the 0.2.0 `quasar-test` harness (Mollusk),
  with token state packed through `spl-token-interface`. The test that ran a cancel and a settlement in
  one transaction runs them as two instructions, back to back.

## 2026-12-22

- `initialize_market` can only be called by the program's upgrade authority (new error `NotUpgradeAuthority`, appended to the error enum so existing codes keep their numbers). Any wallet could call it before. A market's address comes from its two tokens, so the first caller chose the fee, the lot sizes and the market authority for that pair for good. The instruction takes a new read-only account, `program_data`, after `fee_vault` and before `rent`; clients must pass the program's `ProgramData` address. New test: `only_the_upgrade_authority_can_create_a_market`.

## Unreleased - 2026-10-05

### Added

- `close_order` and `close_market_user`, so a participant's rent comes
  back. Nothing closed an `Order` or `MarketUser` account before, so every
  order and every registration cost its owner the rent for good.
  `close_order` closes a Filled or Cancelled order to its owner, who signs;
  both statuses have already left the slab and the owner's open-order list,
  and a cancel has already credited its refund, so nothing refers to the
  account. An Open or PartiallyFilled order gets the new `OrderNotClosable`.
  `close_market_user` closes the owner's `MarketUser` when `open_orders_len`
  is zero and both unsettled balances are zero, else the new
  `MarketUserNotClosable`; the owner can register again afterwards. Either
  signed by anyone but the owner gets `Unauthorized`. Discriminators 8 and
  9. Tests: `close_order_returns_a_cancelled_orders_rent`,
  `close_order_returns_a_filled_orders_rent`,
  `close_order_refuses_a_resting_order`,
  `close_order_refuses_a_partially_filled_order`,
  `close_order_refuses_a_non_owner`,
  `close_market_user_returns_rent_when_nothing_is_open_or_owed`,
  `close_market_user_refuses_an_open_order`,
  `close_market_user_refuses_an_unsettled_balance`,
  `close_market_user_refuses_a_non_owner`.

### Changed

- The tests mint NVDAx with its onchain 8 decimals over USDC's 6, so
  `base_lot_size` is 100: a 5-lot ask locks 500 raw base and the pause
  tests' 7-lot ask locks 700. The README's two-lot example uses the same
  figures.

## Unreleased - 2026-10-04

### Added

- `pause_market` and `resume_market`, signed by the market authority
  (anyone else gets `NotMarketAuthority`). `pause_market` clears
  `Market.is_active`, which `initialize_market` set and nothing cleared, so
  the `MarketPaused` refusal in `place_order` can now happen.
  `resume_market` sets the flag again. A pause stops new orders and nothing
  else: `cancel_order`, `settle_funds` and `withdraw_fees` do not read the
  flag. Tests: `pause_market_refuses_new_orders_with_market_paused`,
  `paused_market_still_cancels_and_settles_a_resting_order`,
  `paused_market_still_pays_out_fills_and_withdraws_fees`,
  `resume_market_accepts_orders_again`,
  `only_the_market_authority_can_pause_or_resume`.

## 2026-09-23

### Added

- A full side of the book evicts instead of refusing. When a side already
  holds its 512 orders, an order that beats the side's worst price removes
  that worst order and rests in its place. The evicted order is refunded
  through its owner's unsettled balance, as a cancel is, and stamped
  Cancelled. An order that does not beat the worst price still gets
  `OrderBookFull`. The caller passes the worst order and its owner's
  `MarketUser` after the maker pairs, or only the order when it is their
  own. New errors: `MissingEvictedAccounts`, `EvictedAccountMismatch`.

### Fixed

- A side holds 512 orders, not 1024: every order after the first adds a
  leaf and an inner node to the side's 1024-node tree. `MAX_ORDERS_PER_SIDE`
  now says so.

## 2026-09-22

### Changed

- The base, quote, and fee vaults are PDAs of the market, at seeds
  `["base_vault", market]`, `["quote_vault", market]` and
  `["fee_vault", market]`, instead of token accounts at public keys the client
  generated. Clients derive the vault addresses instead of generating and
  signing with three extra keys. The market still records each address and
  every handler still checks the vaults it is passed against that record.
  The order book stays a client-allocated account: at about 180 KB it is too
  large for the program to create. Tests derive the vaults instead of
  generating them.

## [2026-07-22]

### Changed

- Migrated to Quasar 0.1.0 (`0.1.0-release` branch, rev `be60fca`): Quasar.toml
  rewritten to the 0.1.0 schema, `idl-build` feature and `lib` crate-type added,
  and tests rewritten from the direct QuasarSVM harness to `quasar-test`
  (`#[quasar_test]` fixtures, `crate::cpi` instruction builders — including
  `remaining_accounts` for crossing maker orders — and `Outcome` assertions).
  The `quasar-svm` git dev-dependency is gone; compute-unit assertions were
  dropped pending recalibration under 0.1.0. Program-source fix for 0.1.0:
  `Seed` is no longer in the prelude, so `place_order.rs`, `settle_funds.rs`,
  and `admin/withdraw_fees.rs` now import it from `quasar_lang::cpi`.

## 2026-07-07

Added this changelog. Changes prior to this date were tracked in git history only.
