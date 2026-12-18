# Solana Perpetual Futures (Quasar)

A [Quasar](https://quasar-lang.com/docs) port of the Solana perpetual futures example.
The design, math, and behaviour match the Anchor implementation at
[`../anchor`](../anchor). Read that README for the full walkthrough of the
oracle-priced, pool-collateralized model, the funding mechanism, and the money
math. This page only covers what differs in the Quasar version.

**Pool upgrades.** New pools initialize `net_entry_funding` to zero. For an existing pool, update the account layout and reconstruct this signed total from all open positions at one snapshot before resuming operations. Resizing alone cannot reconstruct historical funding.

**Who can create a pool.** Only the program's upgrade authority can call
`initialize_pool`. A pool's address comes from its collateral token and oracle
feed, so there is one pool per pair, and its fees, margins and authority are
fixed when it is created. If anyone could call it, the first caller would
choose those parameters for the pair. The upgrade authority already controls
the program's code, so this trusts nobody new. `initialize_pool` takes the
program's `ProgramData` account as `program_data`, after `custody_vault` and
before `token_program`, reads the upgrade authority from it, and refuses any
other signer with `NOT_UPGRADE_AUTHORITY` (24).

## Differences from the Anchor version

- **One position per trader per pool.** The Anchor version seeds the position
  PDA by side (`[b"position", pool, owner, side]`) so a trader can hold a long
  and a short at once. Here the position PDA is `[b"position", pool, owner]`
  and the side is stored in the account. A trader therefore holds a single
  open position per pool here.
- **A hand-declared `LastRestartSlot` sysvar.** quasar-lang ships only the
  Clock and Rent sysvars, so `src/last_restart.rs` declares the 8-byte layout
  and implements Quasar's `SysvarData` for it, which reads it with the same
  `sol_get_sysvar` syscall.
  `read_oracle_price` uses it to reject prices published before a cluster
  restart, which slot-based staleness alone cannot catch (a halt passes hours
  of wall-clock time in zero slots).
- **Oracle feed in tests.** Rather than a separate mock-oracle program, the
  tests write the feed account's bytes directly (price, scale, last-update
  slot, confidence) as a system-owned account, and the program reads them the
  same way it would read a real oracle feed. The pool records the program that
  owns the feed account at creation on `Pool.price_feed_program` and every
  read refuses a feed account owned by any other program with
  `PRICE_FEED_NOT_FROM_ORACLE` (23); here that recorded program is the system
  program, and `open_rejects_price_feed_from_another_program` rewrites the
  feed with another owner to show the refusal is on the owner alone.
- **State writes** use Quasar's zero-copy field accessors (`field()` /
  `set_field(..)`) and `set_inner`, rather than Anchor's `Account` mutation.
- **Hand-built token calls.** Quasar 0.2.0's `quasar_spl::token` provides
  `transfer`, `mint_to`, `burn` and `close_account` only, and its
  `init(..), mint(..)` and `init(..), token(..)` take no `seeds`.
  `src/token_calls.rs` builds `TransferChecked`, `InitializeAccount3` and
  `InitializeMint2` by hand, and `initialize_pool` creates the LP mint and the
  custody vault at their PDAs itself. Token accounts the handlers create when
  missing are loaded as signers, so a client signs for them with their
  keypairs.

## Testing

Tests in `tests/perpetual_futures.rs` run in-process on Mollusk through
`quasar-test`. They load the compiled program and SPL Token, set up a collateral mint, oracle feed, and funded
wallets, then exercise:

- pool creation refused to anyone but the program's upgrade authority
  (`only_the_upgrade_authority_can_create_a_pool`)
- pool initialization, including its checks on the initial margin (above the
  maintenance margin, at most 10,000 basis points), the close fee (below the
  maintenance margin) and the price band (above zero, below 10,000 basis
  points)
- liquidity add/remove, the first deposit on both sides of the withheld
  minimum (`first_deposit_below_minimum_fails`), and share inflation through a
  provider's own trades
- opening and closing a long in profit, and the initial margin on both sides
  of its boundary
- stale-price, pre-restart-price, and wide-confidence rejection, and a feed
  account owned by another program refused on the owner alone
  (`open_rejects_price_feed_from_another_program`)
- the funding-rate maximum, an operator's wallet on the lighter side earning
  only the fixed rate, and the exact funding a long pays over its time open,
  which follows seconds rather than slots (`funding_follows_seconds_not_slots`)
- the price band: opens, closes, deposits and withdrawals refused when the
  oracle jumps outside it, liquidation running outside it, the exact average
  after one `update_price_average`
  (`single_update_moves_average_by_elapsed_fraction`), and repeated updates
  walking the average to a genuine move until trading resumes
  (`price_average_catches_up_after_genuine_move`), and one manipulated read
  after an idle window leaving the average where it was
  (`one_manipulated_read_after_idle_does_not_move_average`)
- liquidation, and fee collection
- a liquidation charging the close fee before the liquidator's fee and the
  trader's refund (`liquidation_charges_the_close_fee_first`)
- the liquidation refund reaching only the trader: `liquidate_position` requires
  `trader_collateral` to be a token account for the collateral token, owned by the
  position's owner, so a liquidator who names an account of their own is
  refused with `quasar-spl`'s `Authority` error
  (`liquidation_refund_must_go_to_the_position_owner`)
- every fee and the maintenance requirement rounding up
  (`fees_and_maintenance_requirement_round_up`), and `basis_points_of` at
  its boundaries
- profit/loss floored toward negative infinity and funding rounded toward
  positive infinity, so a fraction of a minor unit always goes to the pool
  (`position_pnl_rounds_against_the_trader`,
  `position_funding_rounds_against_the_trader`)
- the pool valued rounding up for a deposit and down for a withdrawal, so
  liquidity-provider shares are priced against the provider
  (`add_liquidity_values_the_pool_rounding_up`,
  `remove_liquidity_values_the_pool_rounding_down`)
- the haircut: a position opening without full backing, profit paid in full
  while the pool backs it, two winners each paid exactly half when the pool is
  stressed (`haircut_scales_profit_when_pool_stressed`), the insurance fund
  paying a profit beyond `liquidity`, a winner offset by an open loser paid
  the pool's whole backing rather than refused
  (`winner_offset_by_open_loser_is_paid_not_refused`), and a winner the pool
  also owes funding paid the haircut fraction of its profit and funding
  together rather than refused, or both in full when the pool backs them
  (`winner_owed_funding_in_stressed_pool_is_paid_not_refused`,
  `winner_owed_funding_in_backed_pool_is_paid_in_full`), and a losing position
  owed funding netting profit/loss against funding before any haircut so it
  closes cleanly rather than deadlocking
  (`loser_owed_funding_in_stressed_pool_is_not_deadlocked`)
- the profit warm-up on both sides of its boundary
  (`profit_blocked_before_maturation`, `profit_realized_after_maturation`),
  and a loss closing in the slot it opened
- the insurance fund: its exact share of each fee, a bankrupt position's
  deficit paid by the fund, and a bankrupt position liquidated for no fee with
  the fund paying before the providers
  (`liquidation_of_bankrupt_position_charges_insurance_before_liquidity`)
- withdrawals capped at `liquidity` while traders are down
  (`remove_liquidity_capped_at_liquidity`), and while funding is owed, paid
  in full once the position closes
  (`withdrawal_capped_at_liquidity_while_funding_is_owed`)
- liquidity-provider shares priced with the funding open positions have
  accrued, so a liquidity round trip around a position's close recaptures
  none of its funding
  (`liquidity_round_trip_around_a_close_does_not_recapture_funding`)

Program errors are `ProgramError::Custom` codes listed in
`instructions/shared.rs`, with the same names as the Anchor version's
`PerpError` variants in upper snake case: `INITIAL_MARGIN_NOT_MET` (2),
`INITIAL_MARGIN_NOT_ABOVE_MAINTENANCE` (19), `INVALID_PRICE_DEVIATION` (20),
`PRICE_OUTSIDE_BAND` (21), `PROFIT_NOT_MATURED` (22),
`PRICE_FEED_NOT_FROM_ORACLE` (23) and `NOT_UPGRADE_AUTHORITY` (24) among them.
`update_price_average` is discriminator 7. `initialize_pool` takes the Anchor
version's `PoolParameters` fields as the fields of `InitializePoolArgs`, ending
with `insurance_fee_bps` and `profit_warmup_slots`.

```bash
quasar build
quasar test
```

`quasar build` first, so the tests can load the compiled program from
`target/deploy/`.
