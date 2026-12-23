# Transfer Hook - Transfer Cost (Anchor)

> [!NOTE]
> This is the **Anchor v2** copy of this example. Every `anchor` command on this page
> needs the v2 CLI: `cargo install anchor-cli --version 2.0.0-rc.4 --locked` (avm has
> no prebuilt binary for this pre-release). The Anchor v1 version of this example is in
> [`../anchor-v1`](../anchor-v1/).

Charge an additional fee on each transfer via hook logic.

See also: the [repository catalog](../../../../../README.md).

## Major concepts

- Transfer hook
- Fee collection on transfer

## Which transfers the hook charges

Every holder of a token that uses this hook approves the hook's `delegate` account to spend their
wrapped SOL, and the hook uses that approval to collect the fee. The hook charges only when both
of these hold:

- The source token account's `transferring` flag is set, which the Token Extensions program does
  for the length of its call into a transfer hook.
- The mint being transferred names this program as its transfer hook.

The second check matters because the flag does not say which hook is being called. Without it,
another mint's hook program could call this one during its own transfer and charge a wallet that
never sent this token.

## The fee token

The fee is charged in wrapped SOL and in no other token. The hook's `wsol_mint` account must be
the wrapped SOL mint, `So11111111111111111111111111111111111111112`, which the program holds as
the `WSOL_MINT` constant. Any other mint in its place fails with `FeeTokenIsNotWrappedSol`. The
two fee token accounts must be token accounts of that mint, one owned by the sender and one by the
delegate, so the fee can only move as wrapped SOL from the sender to the delegate.

Without this check, a call that named a token Mallory created as the fee token would pay the fee
in her token, which is worth nothing.

## One counter per token

Each token that uses this hook has its own counter account, at the address derived from the seeds
`"counter"` and the token's mint address. Setting up the hook accounts for a token creates that
token's counter, and the hook adds to it on each transfer of that token. Any number of tokens can
use one deployed copy of the program, and a transfer of one token does not change another token's
count.

The count is a `u64`, so it cannot fill up in practice. The hook fails if adding one would overflow
the count, so a count that could fill up would stop every transfer of the token.

## Setup

From this directory (`tokens/token-extensions/transfer-hook/transfer-cost/anchor/`):

```bash
anchor build
```

Prerequisites: [Agave](https://docs.anza.xyz/) CLI (version in `Anchor.toml` `[toolchain]`), [Anchor](https://www.anchor-lang.com/docs).

## Testing

Tests run in-process with [LiteSVM](https://www.anchor-lang.com/docs/testing/litesvm). No local validator.

```bash
anchor test
```

This runs `cargo test` as configured in `Anchor.toml`. Tests call instruction handlers and check onchain state.

The tests put a wrapped SOL mint at its real address, and Bob wraps SOL and approves the delegate
before each hook call. They cover a transfer that is charged, a mint that uses another hook
program, a fee token that is not wrapped SOL, one counter per token, and a count past 255.

## Usage

Read the program `programs/` source and `Anchor.toml` for deployed program IDs. For deployment, use `anchor build && anchor program deploy` against your target cluster.
