# Solana Options (Quasar)

A [Quasar](https://quasar-lang.com/docs) port of the Solana options example.
The design, math, and behavior match the Anchor implementation at
[`../anchor`](../anchor). Read that README for the full walkthrough of the
fully collateralized, physically settled venue. This page only covers what
differs in the Quasar version.

## Differences from the Anchor version

- **`kind` and `status` are `u8`.** Quasar instruction arguments and
  zero-copy fields are plain integers, so the Anchor sibling's `OptionKind`
  and `OptionStatus` enums become the constants in `constants.rs`:
  `KIND_CALL` / `KIND_PUT` and `STATUS_LISTED` / `STATUS_HELD` /
  `STATUS_EXERCISED`.
- **`write_option` and `buy_option` take their terms as separate
  arguments** (`kind`, `underlying_amount`, `strike_amount`, `premium`,
  `expiry`) rather than the Anchor sibling's `OptionTerms` struct. As there,
  `buy_option` refuses a purchase with `OptionTermsChanged` unless the option
  still has exactly the terms the buyer passed, so a writer cannot cancel and
  rewrite the option at the same `id` on worse terms while the purchase is on
  its way (`buy_option_refuses_a_switched_option`).
- **The writer's underlying account is created if needed; every other token
  account must already exist.** `write_option`, `cancel_option`,
  `reclaim_collateral` and `collect_proceeds` take the writer's underlying
  account as their associated token account, created if needed at the
  writer's expense by a call to the Associated Token Account program's
  `CreateIdempotent`, so a put writer who has never
  held the underlying can write, cancel, reclaim and collect
  (`put_writer_without_an_underlying_account_writes_and_reclaims`,
  `put_writer_without_an_underlying_account_writes_and_cancels`). The Anchor
  version also uses `init_if_needed` for a call holder's underlying account
  at exercise, and creates the writer's quote account in `write_option` and
  the admin's fee account in `collect_fees`; here the writer's quote account,
  the admin's fee account and a holder's token accounts must already exist.
- **The writer's premium account is bound in the handler.** The Anchor
  version derives it as the writer's associated token account; here
  `buy_option` checks that the account passed as `writer_quote` is owned by
  the writer and holds the quote token, so a buyer cannot route the premium
  to themselves (`buy_refuses_a_premium_account_the_writer_does_not_own`).
- **A writer buying their own option is refused by the duplicate-account
  check, not by a token-account constraint.** The Anchor version refuses it
  with `ConstraintDuplicateMutableAccount` because the premium's source and
  destination resolve to the same associated token account. Here the writer's
  address would sit in the `buyer` and `writer` slots at once, so the runtime
  hands the program the second as a duplicate of the first, and Quasar's
  account parsing refuses it with `DuplicateAccount` before the handler
  runs, whichever of the writer's token accounts the premium would come from
  (`writer_cannot_buy_their_own_option`). The same check is what refuses one
  mint on both sides of `initialize_market`.
- **Anyone can create a market, as in the Anchor version.**
  `initialize_market` takes `market_id` and `fee_bps`, and the market's
  address is a PDA of the two tokens, the admin's address and `market_id`, so
  a pair of tokens can have many markets and no wallet can create one at the
  address another wallet's market has. The other instructions check the
  market's address against the `admin` and `market_id` the market stores.
  Creating the same market twice fails with the System Program's
  `AccountAlreadyInUse` error (`creating_the_same_market_twice_is_refused`).
- **`TransferFeeNotSupported` is never returned.** This version takes Classic
  Token Program tokens only, which cannot carry a transfer fee. `OptionsError`
  keeps the variant at 6011 so that the two versions list the same errors
  with the same codes: Quasar's `#[error_code]` numbers errors by position
  and takes no explicit codes.
- **State reads and writes** use Quasar's generated getters and setters
  (`option.status()`, `option.set_status(..)?`) and `set_inner`, rather than
  Anchor's account mutation.

## Testing

```bash
quasar build
quasar test
```

The tests in `tests/options.rs` run in-process with
[`quasar-test`](https://github.com/blueshift-gg/quasar), with classic SPL
Token and the Associated Token Account program loaded beside the program.
They set up both mints, a venue at a 1% fee, and the five characters with
their token accounts, warp the clock to a fixed start time so the week-long
expiry is deterministic, then walk the call from write to collected strike
and from purchase to expiry and reclaim, and the put from write to exercise
and from purchase to expiry and reclaim
(`reclaim_collateral_after_expiry_returns_the_strike_to_the_put_writer`),
pin every balance to the minor unit, check that the fee on a premium that is
not a multiple of the rate rounds up and the writer receives the rest
(`fee_rounds_up_and_the_writer_takes_the_remainder`), count the token
transfers a purchase makes (two, or one on a zero-fee venue), and check the
custody ledger against the vault balances after every lifecycle step. Every
gate has a test
that proves it shuts and fails with the expected error code: the expiry
boundary from both sides, cancel after sale, buy after sale or expiry, a
buy whose terms the writer switched by cancelling and rewriting the option,
a writer buying their own option, a premium account the writer does not own,
exercise by a non-holder, collection by a non-writer or before exercise,
reclaim after exercise, fee collection by a non-admin, a second sweep with
nothing owed, fee collection on one market by the admin of another, and the
parameter checks at market and write time. Four more tests cover market
creation: two wallets each open a market for the same pair with the same
`market_id` and get different addresses, a wallet cannot create a market at
the address another wallet's market has, one wallet opens a second market
for the same pair, and creating the same market twice fails.
