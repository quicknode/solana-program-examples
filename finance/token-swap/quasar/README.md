# Solana Token Swap AMM (Quasar)

A constant-product AMM on Solana, written with Quasar: pools, liquidity, swaps with slippage guards.

See also: [Token Swap overview](../README.md) and the [repository catalog](../../../README.md).

## Major concepts

- Pool PDA and LP tokens
- See [finance/token-swap/README.md](../token-swap/README.md)

## Slippage protection

All three money-moving flows take a caller-supplied floor and revert with a
named `AmmError` if the floor is not met:

- `deposit_liquidity(amount_a, amount_b, minimum_lp_tokens_out)` treats
  `amount_a` / `amount_b` as upper bounds: one side is used in full and the
  other is scaled down to the current pool ratio (never up). If the LP tokens
  minted would fall below `minimum_lp_tokens_out`, the deposit reverts with
  `DepositBelowMinimum`.
- `withdraw_liquidity(amount, minimum_token_a_out, minimum_token_b_out)`
  reverts with `WithdrawalBelowMinimum` if either side of the proportional
  payout falls below its floor.
- `swap_tokens(input_is_token_a, input_amount, min_output_amount)` reverts
  with `SlippageExceeded` if the constant-product output falls below
  `min_output_amount`.

Requesting more than the caller's token balance fails fast with
`InsufficientBalance` rather than clamping, so the caller's slippage math
always refers to the amounts actually moved. Error codes live in
`src/error.rs` and start at 6000, matching the Anchor variant's offset.

## One pool per pair, and no trading against an empty side

`initialize_pool` requires `mint_a` to sort strictly below `mint_b`, failing
with `InvalidMintOrder` otherwise, so each pair of mints has exactly one pool
rather than an (X, Y) pool and a (Y, X) pool splitting its liquidity. Passing
the same mint as both fails earlier, with Quasar's `DuplicateAccount` (3000),
since the runtime hands the program the second slot as a duplicate of the
first.

`swap_tokens` refuses to trade while either LP-claimable reserve is zero,
failing with `EmptyPoolReserve`. Against an empty input side the
constant-product formula pays out the whole opposite reserve, and the
invariant check cannot catch it because the pre-trade product is zero.
`swap_rejects_empty_reserve` runs that swap against a pool whose `pool_a` was
emptied by hand, a state no instruction produces now that every pool opens
with its creator's deposit.

## Setup

From `finance/token-swap/quasar/`:

```bash
quasar build
```

Prerequisites: [Quasar](https://quasar-lang.com/docs) CLI and [Agave](https://docs.anza.xyz/) toolchain (see `Quasar.toml`).

## Testing

In-process tests in `tests/token_swap.rs`, run on Mollusk through `quasar-test`:

```bash
quasar test
```

Tests build each instruction with its generated `instruction(..)` builder, run
it against the compiled program and the SPL Token program, and assert onchain
state. No local validator.

## Hand-built token calls

Quasar 0.2.0's `quasar_spl::token` provides `transfer`, `mint_to`, `burn` and
`close_account` only, and its `init(..), mint(..)` and `init(..), token(..)`
take no `seeds`. `src/token_calls.rs` builds `TransferChecked`,
`InitializeAccount3` and `InitializeMint2` by hand, and `initialize_pool`
creates the LP mint, both reserves and the creator's LP token account itself.
Token accounts that `deposit_liquidity`, `withdraw_liquidity` and
`swap_tokens` create when missing are loaded as signers, so a client signs
for them with their keypairs.

## Usage

Read `src/` and `Quasar.toml`. Compare with the [Anchor](../anchor/) variant in the same example where present.
