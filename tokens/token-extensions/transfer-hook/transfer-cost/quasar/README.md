# Transfer Hook - Transfer Cost (Quasar)

Additional fee on each transfer via the hook.

See also: the [repository catalog](../../../../../README.md).

## Major concepts

- Transfer hook
- Fee collection

## One counter per token

Each token that uses this hook has its own counter account, at the address derived from the seeds
`"counter"` and the token's mint address. Setting up the hook accounts for a token creates that
token's counter, and the hook adds to it on each transfer of that token. Any number of tokens can
use one deployed copy of the program, and a transfer of one token does not change another token's
count.

The count is a `u64`, so it cannot fill up in practice. The hook fails if adding one would overflow
the count, so a count that could fill up would stop every transfer of the token.

## Calls outside a transfer

Anyone can send a program a transfer hook instruction, not only the Token Extensions program. The
hook checks that the source token account is owned by the Token Extensions program, belongs to the
mint and owner passed in, and has its `transferring` flag set. The Token Extensions program sets
that flag only for the length of a transfer, so a direct call fails with
`TransferError::IsNotCurrentlyTransferring` and is not counted.

## Setup

From `tokens/token-extensions/transfer-hook/transfer-cost/quasar/`:

```bash
quasar build
```

Prerequisites: [Quasar](https://quasar-lang.com/docs) CLI and [Agave](https://docs.anza.xyz/) toolchain (see `Quasar.toml`).

## Testing

In-process tests via **Mollusk** (`framework = "mollusk"` in `Quasar.toml`). They run the
program that `quasar build` writes to `target/deploy/`, so build first:

```bash
quasar build
quasar test
```

Tests invoke instruction handlers and assert onchain state. No local validator.

## Usage

Read `src/` and `Quasar.toml`. Compare with the [Anchor](../anchor/) variant in the same example where present.
