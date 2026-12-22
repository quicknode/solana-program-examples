# Solana Managed Fund (Quasar)

A manager-run investment fund on Solana, written with Quasar. A manager assembles a basket of curator-approved
assets at target weights; anyone can deposit USDC and receive shares priced at
the fund's net asset value, and each deposit is immediately deployed into the
basket by swapping USDC into every asset at its weight. Withdrawals burn shares
and redeem a proportional slice of every vault, paid in kind. This is the shape
of a mutual fund. Some platforms call the product a vault strategy, and this
example was called `vault-strategy` until it was renamed `managed-fund`.

This is a [Quasar](https://github.com/blueshift-gg/quasar) port of the Anchor
example in [`../anchor`](../anchor). It contains two programs, each its own
Quasar project:

- `managed-fund/` - the fund itself (program ID
  `VLT5W7bqhRN4nCdRpXm8UfHRxZd9EuZGqiSAkGHQfGh`).
- `mock-swap-router/` - a stand-in constant-rate swap venue the fund trades
  through (program ID `SWPR8Rk3aq3DrDGLdaANq7xCMnXoUFUJWJJmCWxc8Jm`). Its
  `RouterConfig` account (`["router_config"]`) is both its state and its
  signer: it owns the USDC treasury, is the mint authority of every asset it
  mints, and signs the router's token CPIs with its own seeds, as the Fund
  PDA does for the vaults. Only the router program's upgrade authority can
  create it: `initialize_router` takes the router's `ProgramData` account
  (`program_data`, after `router_config` in its account list), reads the
  upgrade authority from it, and fails with `NotUpgradeAuthority` for any
  other signer. That wallet already controls the router's code, so this
  trusts nobody new; otherwise the first wallet to call would become the
  authority and set the rate every swap trades at.

Both share the same program IDs as the Anchor build. The mock router mints an
asset against USDC at an admin-set fixed rate, standing in for a real AMM or
aggregator so the example is self-contained.

## How it works

A separate registry authority curates a registry of assets, binding each
approved mint to its official price feed. This authority is deliberately not the
fund manager: it vets which real assets and feeds are safe, and the manager
only chooses among them, so a manager can never list a token they mint
themselves or pair a real mint with a feed they control.

- `initialize_registry` records the curator; `approve_asset` approves a mint
  and records its price feed. The registry holds no list: an asset is approved
  exactly when its `ApprovedAsset` account exists.
- A manager opens a basket with `initialize_fund` (choosing a management fee
  and a slippage tolerance), then adds approved assets with `add_asset`, each
  at a target weight in basis points. The weights must sum to 100% before the
  fund accepts deposits, so every deposit is fully invested. `set_weight`
  retunes a weight or retires an asset by setting it to zero.
- `deposit` deploys the incoming USDC across the basket by swapping a
  weight-sized slice into each asset through the router, then mints shares for
  the value the deposit added to the fund (the assets the swaps bought, valued
  at the oracle price, plus any USDC no swap spent) against the fund's net
  asset value before the deposit (the recorded USDC plus every recorded asset
  holding valued at its oracle price). A swap may deliver up to
  `max_slippage_bps` less than the oracle price says; pricing the shares on
  the value received keeps that loss with the depositor instead of sharing it
  with every holder. `minimum_shares` is checked against the final count. The first
  deposit into an empty fund is priced one-to-one and locks `MINIMUM_SHARES`
  (1,000) of itself: they are counted in `total_shares` and minted to nobody,
  so the depositor receives `deposit - 1,000` shares and a first deposit of
  1,000 minor units or fewer is refused (`FirstDepositTooSmall`, or
  `ZeroSharesMinted` at 1,000). A deposit worth less than one share
  would be recorded and mint nothing, so it is refused too
  (`ZeroSharesMinted`), as is one so small that a swap returns none of its
  asset (`DepositTooSmall`).
- The valuation and every payout use the holdings the fund has recorded
  (`usdc_holdings`, and `asset_holdings` stored as little-endian u64s because
  zero-copy accounts hold byte arrays only), not the vaults' token balances.
  Tokens transferred straight into a vault are outside the fund, so a donation
  cannot inflate the share price, the first-depositor attack. The same attack
  made through `deposit`, whose USDC is recorded, is closed by the two rules
  above: with a supply of one share, a deposit worth just under that share
  would mint nothing and double the share's price for free, until the next
  depositor's USDC minted zero shares. With 1,000 shares locked the supply
  cannot be brought that low, and raising the share price costs a thousand
  times the increase. `test_share_price_cannot_be_inflated_through_deposits`
  runs the attack, and `test_deposit_rejects_zero_shares` and
  `test_first_deposit_locks_minimum_shares` check the two rules.
- `withdraw` burns shares and pays out a proportional slice of the USDC vault and
  every asset vault, in kind.
- `rebalance(sell_index, buy_index)` sells one asset for USDC and buys another
  with it, restoring the target weights as prices drift. Anyone may call it,
  because the program sizes the trade: it values every asset (the same five
  accounts per asset as `deposit`), requires the asset sold to sit above its
  target by at least the fund's `rebalance_threshold_bps` of the fund's value
  (`DriftBelowThreshold`; a retired asset may always be sold) and the asset
  bought to sit below its own (`NotUnderweight`), and trades the smaller of the
  two gaps. A fund at its targets has no trade to make, so nobody can churn it.
  The threshold is set at creation between 100 and 2,000 basis points
  (`RebalanceThresholdOutOfRange`) and never changes. Both legs are floored to
  the oracle price so a bad swap route reverts, and the buy leg spends only what
  the sale brought in.
- `collect_fees` accrues the time-based management fee by minting fresh shares to
  the manager, diluting holders at the configured annual rate. The fee rounds
  up: a fraction of a share owed is minted as a whole share, so the rounding
  dilutes the holders rather than shorting the manager.

Every swap and rebalance leg is bounded by the registered price feed: the
program computes the oracle-implied output and rejects any swap that falls short
by more than the fund's slippage tolerance. Values scale by each asset's mint
decimals, recorded when the asset is added, and by the exponent each Pyth feed
reports (−8 for crypto USD feeds, −5 for US equities), so a basket can mix
assets of any precision.

## Accounts and PDAs

- **Registry** `["registry", authority]` and **ApprovedAsset**
  `["approved_asset", registry, mint]` - the curator record and, one account per
  approved mint, the asset set with each mint's price feed.
- **Fund** `["fund", index]` - one basket, addressed by a counter. Holds
  the manager, registry, share mint, USDC mint, router, fee, slippage, total
  shares, and running weight sum. The Fund PDA is the authority of the share
  mint and every vault, so the program signs all mints and payouts.
- **AssetConfig** `["asset", fund, index]` - one basket asset (mint, copied
  price feed, vault, target weight). The set is the contiguous range
  `0..asset_count`, so a valuation can re-derive every asset and refuse to
  proceed if one is missing.
- **Share mint** `["share_mint", fund]`, **USDC vault**
  `["usdc_vault", fund]`, and per-asset vaults `["asset_vault", fund, index]`.

`deposit` and `withdraw` reference every asset at once, so the client passes the
per-asset accounts as remaining accounts (five per asset for deposit, four for
withdraw), in index order. The client marks each vault and asset mint writable
(and, in a withdrawal, each recipient token account), and the rest read-only:
the client Quasar generates passes remaining accounts all read-only, so the
tests set those flags themselves. Quasar refuses an account passed twice in one
instruction, so every remaining account must be distinct.

## Safety and custody

- Deposited USDC and every asset sit in program-owned vaults whose authority is
  the Fund PDA; only the deployed program can move them, and it does so only
  along deposit, withdraw, and rebalance. There is no manager path to withdraw
  holdings, nor to choose a trade: rebalancing is sized by the program.
- Value computations use u128 intermediates with checked arithmetic, flooring
  in the fund's favour: a depositor's shares and a withdrawer's payout round
  down. Deposit values each asset rounding up
  (`asset_value_in_usdc_rounded_up`), so NAV is never understated by rounding
  and the floored share count cannot hand a depositor a share the holders paid
  for (`test_deposit_values_assets_rounding_up`). The management fee rounds
  up, so the manager is never minted less than the fee owed. Rebalance's
  sell-leg slippage floor rounds up too
  (`asset_value_share_in_usdc_rounded_up`), so it is never looser than the
  tolerance (`test_rebalance_sell_floor_rounds_up`).
- The management fee is capped (10% per year) and the slippage tolerance is
  capped (10%), so neither can be configured to drain the fund.
- Price feeds are validated against the address recorded on the asset config and
  rejected if stale or non-positive, or if posted at or before the last cluster
  restart. Under Alpenglow the Clock's timestamp trails real time after a halt,
  so a pre-halt price can still pass the 60-second check; `load_price` also
  requires the update's `posted_slot` to be after the `LastRestartSlot`
  sysvar's slot (`PricePredatesRestart`). A price whose confidence interval is
  wider than 1% of the price (`MAX_CONFIDENCE_BPS`) is rejected too
  (`OracleConfidenceTooWide`). `withdraw` reads no price, so investors can
  always leave in kind.
- The feed's fields are read at fixed byte offsets that assume its
  `verification_level` is `Full`, verified by a quorum of Pyth's signers
  (three of five), so `load_price` checks that tag (offset 40) first and
  refuses anything else (`PriceNotFullyVerified`). A `Partial` update encodes
  `verification_level` in two bytes rather than one, which would move every
  later field a byte along.

## What the Quasar port does differently

The valuation, fee, and swap-floor math are identical to the Anchor build. The
differences follow from Quasar's model:

- **The cross-program swap is built by hand.** Anchor generates a typed CPI
  client (`mock_swap_router::cpi::*`); Quasar has no such generation, so each
  swap is a `Cpi` call whose account list and instruction data the program
  constructs directly. The router's address is stored on the fund rather than
  fixed when compiling, so `src/router.rs` wraps the passed router account as
  the callee after the handler checks its key against `Fund::swap_router`. The
  router's instruction wire format (a one-byte discriminator plus two
  little-endian u64s) is encoded inline.
- **The oracle and foreign token accounts are read by raw byte offset** through
  `UncheckedAccount`s, the same field layout the Anchor build parses. The
  remaining accounts are read once into an array (`src/basket.rs`), because
  `deposit` and `rebalance` read each asset's accounts in two passes.
- **The share mint and the vaults are created by hand.** Quasar's `init` with
  `mint(..)` or `token(..)` cannot create an account at a PDA, so
  `initialize_fund` and `add_asset` create each one with the System Program and
  initialize it with a hand-built `InitializeMint2` or `InitializeAccount3`
  call (`src/token_calls.rs`), which also holds a hand-built `TransferChecked`.
- **Pool vaults are program-derived token accounts** rather than associated
  token accounts, matching the other Quasar finance examples.
- **The share mint carries no freeze authority** (it is never used); the Anchor
  build sets it to the fund PDA.
- **The `LastRestartSlot` sysvar, read through quasar-lang.** `load_price`
  reads quasar-lang's built-in `LastRestartSlot` with `FixedSysvar::get`, which
  copies it with the `sol_get_sysvar` syscall, and uses it to reject prices posted before a cluster restart.

## Building and testing

Requires the [Solana toolchain](https://docs.anza.xyz/cli/install) and the
[Quasar CLI](https://github.com/blueshift-gg/quasar). Build both programs before
testing, because the deposit test loads the router's compiled `.so`:

```sh
cargo install --git https://github.com/blueshift-gg/quasar --rev 1515a67 quasar-cli --locked
(cd mock-swap-router && quasar build)
(cd managed-fund && quasar build)
(cd mock-swap-router && cargo test)
(cd managed-fund && cargo test)
```

The router suite (`mock-swap-router/tests/mock_swap_router.rs`) exercises initialize, set-rate,
and a USDC-for-asset swap, and `only_the_upgrade_authority_can_create_the_router`
checks that Mallory, who is not the router's upgrade authority, cannot create
its config (`NotUpgradeAuthority`) and that Maria, who is, can. The fund suite (`managed-fund/tests/managed_fund.rs`) drives
the manager setup (registry, approve asset, fund, add asset) and a two-program
deposit that deploys USDC into the basket through the router CPI, asserting share
minting, vault balances, and treasury flow. A second deposit test shows a price
posted before a cluster restart is rejected until Pyth posts again, and
`test_partially_verified_price_rejected` that a `Partial` Pyth update is refused
while a `Full` one at the same price deposits as before. The
rebalance tests sign as a stranger and check that a fund at its targets, within
its threshold, or just rebalanced cannot be traded
(`test_rebalance_cannot_churn` and its neighbors), and
`test_valuation_scales_by_decimals_and_exponent` runs the story with an
eight-decimal TSLAx on an exponent −5 feed and gets the same share counts, and
`test_valuation_scales_by_nine_decimals_and_exponent` does the same with TSLAx
at nine decimals. `test_wide_confidence_price_rejected`
widens NVDAx's confidence interval to 2% of its price and checks that deposit
and rebalance are refused while withdraw still pays out, and that a band of
exactly 1% is accepted. `test_collect_fees` checks a year's 1% fee on
1,000,000,000 shares is 10,000,000 shares, exactly, and
`test_collect_fees_rounds_up` that a day's fee, 27,397.26 shares, is minted as
27,398. `test_wrong_price_feed_rejected` passes a copy of TSLAx's feed in NVDAx's place
and checks that deposit and rebalance fail with `InvalidPriceFeed`, as
`test_truncated_price_feed_rejected` does for a price account cut off before
its `posted_slot`; `test_non_positive_price_rejected` checks that a price of
zero or below fails with `NegativePrice`, and `test_stale_price_rejected` that
a price 61 seconds old fails with `StalePriceFeed` while one exactly 60 seconds
old is accepted. A withdrawal naming another wallet's token account, or an
account for another asset, fails with `InvalidRecipient`
(`test_withdraw_rejects_recipient_owned_by_someone_else`,
`test_withdraw_rejects_recipient_for_another_mint`), and so do a deposit and a
fee collection minting shares to an account that is not the depositor's or the
manager's (`test_deposit_rejects_share_account_owned_by_someone_else`,
`test_collect_fees_rejects_share_account_owned_by_someone_else`). Each of these
checks that no tokens or shares moved. The two-asset tests mint TSLAx and NVDAx with eight decimals, as the
real tokens are, and USDC with six, so their basket amounts are in
eight-decimal minor units. Every refusal test asserts the error code it fails
with.

## Extending

- Multiple assets per basket (up to the 16-asset cap) with a v0 transaction plus
  an Address Lookup Table for the larger account list.
- A real AMM or aggregator in place of the mock router.
- Deposit and withdraw fees in addition to the time-based management fee.
