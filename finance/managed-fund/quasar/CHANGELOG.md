# Changelog

## 2026-12-18

### Changed

- Ported both programs to Quasar 0.2.0 (rev `1515a67`). Instructions,
  discriminators, account order, account layouts, seeds, custom error codes
  and program IDs are unchanged, and each instruction's data has the same
  bytes. The tests moved to `managed-fund/tests/managed_fund.rs` and
  `mock-swap-router/tests/mock_swap_router.rs` and run on `quasar-test`.
- Clients now pass every account, PDAs included, in field order: the 0.2.0
  generated client derives none of them. It passes remaining accounts
  read-only, so a client marks each vault, asset mint and withdrawal
  recipient writable itself.
- Quasar 0.2.0 refuses any account passed twice in one instruction, with
  `DuplicateAccount` (3000). `test_wrong_price_feed_rejected` now passes a copy
  of TSLAx's feed at its own address in NVDAx's place, and
  `test_withdraw_rejects_recipient_for_another_mint` a second NVDAx account,
  since TSLAx's feed and Alice's NVDAx account were already in the list. Both
  still assert the same errors.
- A wrong fund, share mint, vault, registry, approved asset, asset config,
  router config or treasury address now fails with Quasar's `InvalidSeeds`
  rather than an address mismatch, and `has_one` failures without a custom
  error report Quasar 0.2.0's `HasOne` (3004).
- The share mint and the USDC and asset vaults are created by hand at their
  PDAs, and the router creates its treasury by hand on the first `set_rate`
  and checks its mint and authority on later calls (`Mint` 3100 and
  `Authority` 3101 from quasar-spl). Creating any of them tops up an address
  that already holds lamports instead of failing.
- Mints and token accounts are declared as `InterfaceAccount`s: the 0.2.0 IDL
  cannot describe the classic layout's `COption` fields. `Program<Token>`
  still limits every call to classic SPL Token.
- The program reads quasar-lang's built-in `LastRestartSlot` sysvar and no
  longer declares its own (`src/last_restart.rs` is gone): Quasar seals
  `SysvarData`, so a program cannot implement it for its own type. The
  program no longer depends on `solana-address`, `solana-program-error`
  or `solana-define-syscall`, and the oracle reads accounts without `unsafe`.

### Fixed

- A depositor's slippage was shared with every holder. `deposit` fixed the
  share count from the USDC sent, `floor(usdc_amount × total_shares / NAV)`,
  before it ran the swaps. A swap may deliver up to `max_slippage_bps` (at
  most 10%) less than the oracle price says, so the depositor was minted
  shares for value the fund never received and the shortfall was spread over
  all shares. A 100 USDC deposit into a 900 USDC fund at 1% slippage minted
  100,000,000 shares for 99.0099 USDC of value, and the earlier shares lost
  0.89 USDC. `deposit` now runs the swaps first and mints `floor(value_added ×
  total_shares / NAV)`, where `value_added` is each asset received at its
  oracle price, rounded down, plus the USDC no swap spent, and NAV is the
  fund's value before the deposit. `minimum_shares` is checked against that
  count. The first deposit is still priced 1:1 on the USDC sent: it has no
  other holders. Tested by `test_deposit_prices_shares_on_value_received`. The
  Kani crate adds `deposit_shares_for_value` and
  `proof_deposit_slippage_is_not_shared_with_holders`.

## 2026-12-22

### Fixed

- Anyone could become the mock router's authority. `initialize_router`
  creates the router's one `RouterConfig` account and records its caller as
  the authority, who sets the rate every swap trades at. It accepted any
  signer, so the first wallet to call after deployment held that role for
  good, and Mallory could call before Maria, the deployer, did.
  `initialize_router` now takes the router program's `ProgramData` account as
  `program_data`, placed after `router_config` in the account list, and fails
  with the new `RouterError::NotUpgradeAuthority` (6006) unless the signer is
  the program's upgrade authority. That wallet already controls the router's
  code, so this trusts nobody new. Clients must pass the extra account. The
  router's tests and the fund's tests install the router's `ProgramData`
  account naming their authority wallet, and
  `only_the_upgrade_authority_can_create_the_router` in
  `mock-swap-router/src/tests.rs` checks that Mallory is refused and Maria
  succeeds; with the check removed it fails because Mallory's transaction
  succeeds. The `managed-fund` program is unchanged.

## 2026-12-16

### Fixed

- The share price could be inflated through `deposit`. The program prices
  shares from recorded holdings, so a transfer straight into a vault cannot
  move the price, but `deposit` accepted a deposit that minted zero shares and
  recorded its USDC. An attacker holding a supply of one share could deposit
  just under that share's worth, mint nothing, and double the share's price for
  free; once a share was worth more than a victim's deposit, that deposit minted
  zero shares and belonged to the attacker. `deposit` now refuses a deposit that
  would mint no shares (`ZeroSharesMinted`), and a fund's first deposit locks
  `MINIMUM_SHARES` (1,000), counted in `total_shares` and minted to nobody, so
  the supply cannot be brought down to a few shares; a first deposit below that
  fails with `FirstDepositTooSmall`. A first depositor now receives
  `deposit - 1,000` shares, and the tests that asserted a first deposit's share
  count expect that. Tested by
  `test_share_price_cannot_be_inflated_through_deposits`, which fails on the
  old program with `victim got back 0 of 1000000000`, by
  `test_deposit_rejects_zero_shares` and by
  `test_first_deposit_locks_minimum_shares`. Same fix as the Anchor versions.

## Unreleased (2026-11-10)

### Fixed

- `withdraw` now checks that `user_usdc_account` belongs to the withdrawing
  holder and holds USDC, failing with `InvalidRecipient` otherwise, as it
  already did for each asset's recipient and as the Anchor versions do through
  their associated token account constraints. Before, a holder could name
  anyone's USDC account for the USDC leg. Tested by
  `test_withdraw_rejects_usdc_recipient_owned_by_someone_else`, which fails
  without the check.

### Added

- Tests for the price-feed and recipient checks, which no test triggered. Each
  asserts the error and that no tokens or shares moved.
  `test_wrong_price_feed_rejected` passes TSLAx's fresh, fully verified feed in
  NVDAx's place and checks that a deposit and a rebalance both fail with
  `InvalidPriceFeed`; `test_truncated_price_feed_rejected` writes NVDAx's
  price account cut off at 125 bytes, before its `posted_slot`, and checks
  `InvalidPriceFeed`; `test_non_positive_price_rejected` checks that a price of
  zero and one of −$180 both fail with `NegativePrice`;
  `test_stale_price_rejected` checks that a price 61 seconds old fails with
  `StalePriceFeed` and one exactly 60 seconds old is accepted. Four tests
  check `InvalidRecipient`: `test_withdraw_rejects_recipient_owned_by_someone_else`
  (Alice names Bob's TSLAx account), `test_withdraw_rejects_recipient_for_another_mint`
  (Alice names her NVDAx account for her TSLAx),
  `test_deposit_rejects_share_account_owned_by_someone_else` (Bob names
  Alice's share account) and
  `test_collect_fees_rejects_share_account_owned_by_someone_else` (the fee is
  sent to Bob's share account). The tests gain `write_price_feed_account`,
  `withdraw_to` and `balances` helpers. The program is unchanged.

## [Unreleased] - 2026-10-05

### Changed

- The management fee rounds up. `collect_fees` mints
  `ceil(total_shares × fee_bps × elapsed / (10_000 × SECONDS_PER_YEAR))`
  shares to the manager, so a fraction of a share owed is minted as a whole
  share and the rounding dilutes the holders. New `test_collect_fees` checks a
  year's fee on 1,000,000,000 shares is 10,000,000, exactly, and
  `test_collect_fees_rounds_up` that a day's fee, 27,397.26 shares, mints
  27,398.
- The two-asset tests mint TSLAx and NVDAx with eight decimals, as the real
  tokens have, and USDC with six (`ASSET_DECIMALS`, `USDC_DECIMALS`, and
  `SINGLE_ASSET_DECIMALS` for the single-asset fund's asset, replacing
  `DECIMALS`). Every asserted basket amount is in eight-decimal minor units
  and unchanged in major units. `test_valuation_scales_by_decimals_and_exponent`
  keeps running the story with an eight-decimal TSLAx on an exponent −5 feed,
  as the book describes, so it differs from the story in exponent only, and
  the new `test_valuation_scales_by_nine_decimals_and_exponent` runs it with
  TSLAx at nine decimals on the same feed, so the decimals vary as well; both
  get the story's share counts.

### Fixed

- Rebalance's sell floor rounds up. `minimum_usdc_from_sell` floored the
  oracle value of what is sold and then floored the slippage tolerance's share
  of it, so it could sit up to a minor unit below the exact figure. It now
  comes from the new `asset_value_share_in_usdc_rounded_up`, which rounds the
  exact product up in one division. Tested by
  `test_rebalance_sell_floor_rounds_up`: with NVDAx at $200.00000001 a router
  paying 23,759,998 USDC minor units for 11,999,999 NVDAx minor units (99% of
  their value is 23,759,998.001188) is refused with the router's
  `SlippageExceeded`, and one paying 23,759,999 goes through.
- Deposit values the basket rounding up. `deposit` priced shares as
  `usdc_amount × total_shares / nav` with each asset's value in `nav` floored,
  so NAV read up to a minor unit per asset low and a depositor could be minted
  a share more than their USDC bought, paid for by the existing holders.
  `deposit` now values each asset with the new
  `asset_value_in_usdc_rounded_up`, so the floored share count rounds against
  the depositor. `withdraw` reads no price and is unchanged. Tested by
  `test_deposit_values_assets_rounding_up`, where a second 1 USDC deposit
  against a NAV of 999,999.4 mints 1,000,000 shares, not 1,000,001.
- A partially verified Pyth update is refused. `load_price` read the price at
  fixed offsets (price at 73) that assume the one-byte encoding of
  `verification_level`, `Full`. A `Partial { num_signatures }` update encodes
  it in two bytes, so every later field would be read a byte off. `load_price`
  now requires the tag at offset 40 to be `Full` (1) and fails with the new
  `PriceNotFullyVerified` error otherwise. The test feeds now carry the `Full`
  tag. Tested by `test_partially_verified_price_rejected`.

## [2026-10-03]

### Fixed

- Prices with a wide confidence interval are rejected. `load_price` reads the
  Pyth `conf` field (offset 81) and fails with the new
  `OracleConfidenceTooWide` error when it exceeds `MAX_CONFIDENCE_BPS` (100
  bps, 1% of the price). Deposit and rebalance are refused; withdraw reads no
  price and still pays out in kind. Tested by
  `test_wide_confidence_price_rejected`.

## [2026-10-01]

### Fixed

- Valuation scales by each asset's decimals and each Pyth feed's exponent. It
  assumed six decimals and an exponent of −8, so an eight-decimal asset was
  valued 100 times too high. `load_price` reads the exponent at offset 89,
  `AssetConfig` records `decimals` and `Fund` records `usdc_decimals`, and
  `deposit` and `rebalance` use `asset_value_in_usdc` and
  `usdc_to_asset_amount`. The mock router's `usdc_per_token` is now USDC minor
  units per whole token. Tested by
  `test_valuation_scales_by_decimals_and_exponent`.

### Changed

- `rebalance(sell_index, buy_index)` is permissionless and sizes its own trade
  from oracle prices and target weights, once the asset sold is above its
  target by the fund's `rebalance_threshold_bps`, a new `initialize_fund`
  argument bounded to 100..=2,000 with no setter. New errors
  `RebalanceThresholdOutOfRange`, `DriftBelowThreshold` and `NotUnderweight`.
  Before, the manager chose both legs' amounts and could churn a balanced fund
  through slippage. Tested by `test_rebalance_cannot_churn` and the other
  `test_rebalance_*` tests.

## [2026-09-28]

### Changed

- Renamed from Vault Strategy to Managed Fund. The example moved from
  `finance/vault-strategy` to `finance/managed-fund`. The crate is
  `quasar-managed-fund`, the `Strategy` account is `Fund`,
  `initialize_strategy` is `initialize_fund`, the `StrategyNotFullyAllocated`
  error is `FundNotFullyAllocated`, and the fund PDA's seed is `"fund"` instead
  of `"strategy"`, so fund addresses change. The program ID and the program's
  behavior are unchanged.

## [2026-09-22]

### Changed

- Ignore donations. The strategy records what it holds (`usdc_holdings`, and
  `asset_holdings` as little-endian u64s) and prices shares and pays
  withdrawals from those records, not from the vaults' token balances;
  `deposit`, `withdraw` and `rebalance` update them with what each transfer
  actually moved. Tokens transferred straight into a vault cannot inflate the
  share price, and `rebalance` cannot sell or spend them
  (`InsufficientHoldings`). Tested by `donation_does_not_inflate_share_price`.
- Reject a deposit leg that buys nothing (`DepositTooSmall`), which would mint
  shares against a fund worth nothing. Tested by
  `deposit_rejects_leg_that_buys_nothing`.
- Reject Pyth prices from before a cluster restart. Under Alpenglow the
  Clock's `unix_timestamp` may advance by at most twice the slot time elapsed
  since the parent block, so after a halt it trails real time and the
  60-second `publish_time` check would accept a price published just before
  the halt. `load_price` now reads the update's `posted_slot` (offset 125) and
  requires it to be after the `LastRestartSlot` sysvar's slot
  (`PricePredatesRestart`). quasar-lang has no LastRestartSlot sysvar, so
  `src/last_restart.rs` declares the layout and reads it via
  `sol_get_sysvar`. Tested by `deposit_rejects_price_from_before_a_restart`.

## [2026-09-10]

### Changed

- The mock swap router signs as its config account. The router used a second,
  dataless PDA as the owner of its USDC treasury and the mint authority of the
  asset mints. That PDA, its `Seeds` struct, and its seed constant are removed:
  the `RouterConfig` account (`["router_config"]`) now owns the treasury, is
  the mint authority of the asset mints, and signs the router's `mint_to` and
  `transfer_checked` CPIs with its own seeds and stored bump, the way the
  Strategy PDA signs for the share mint and vaults. The extra account is
  dropped from `set_rate`, both swap instructions, the vault's `deposit` and
  `rebalance` contexts, and the hand-built router CPIs, which now pass nine
  accounts instead of ten. Both test suites give the asset mint's mint
  authority to the router config account.

## [2026-07-22]

### Changed

- Migrated both programs (`vault-strategy` and `mock-swap-router`) to Quasar
  0.1.0 (`0.1.0-release` branch, rev `be60fca`): Quasar.toml rewritten to the
  0.1.0 schema, `idl-build` feature and `lib` crate-type added, and tests
  rewritten from the direct QuasarSVM harness to `quasar-test`
  (`#[quasar_test]` fixtures, `crate::cpi` instruction builders — including
  `remaining_accounts` for the per-asset deposit accounts — and `Outcome`
  assertions). The two-program deposit test loads the sibling router's
  compiled `.so` at runtime via
  `test.add(Program::new(ROUTER_ID, &std::fs::read("../mock-swap-router/target/deploy/quasar_mock_swap_router.so")...))`,
  so `quasar build` must run in `mock-swap-router` before the vault-strategy
  tests execute. The `quasar-svm` git dev-dependency is gone; compute-unit
  assertions were dropped pending recalibration under 0.1.0. Program-source
  fix for 0.1.0 in both programs: `Seed` is no longer in the prelude, so the
  instruction files that build signer seeds now import it from
  `quasar_lang::cpi`.

## 2026-07-20

- **`WhitelistEntry` renamed `ApprovedAsset`** (and `whitelist_asset` renamed `approve_asset`, PDA seed `"whitelist"` renamed `"approved_asset"`), naming the account after what it is: one curator-approved asset bound to its official price feed. The unused `AssetNotWhitelisted` error is removed; approval is checked by the `ApprovedAsset` account's existence. Doc comments and README now state that the `Registry` account is the curator record at the root of the approved set, not the list itself.

## 2026-07-07

Added this changelog. Changes prior to this date were tracked in git history only.
