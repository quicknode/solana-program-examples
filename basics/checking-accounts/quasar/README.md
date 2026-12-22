# Checking Accounts (Quasar)

Validate signers, owners, and addresses on incoming [instructions](https://solana.com/docs/terminology#instruction).

See also: [Checking Accounts overview](../README.md) and the [repository catalog](../../../README.md).

## Major concepts

- Compile-time account checks
- Signer and mut constraints

## Setup

From `basics/checking-accounts/quasar/`:

```bash
quasar build
```

Prerequisites: [Quasar](https://quasar-lang.com/docs) CLI and [Agave](https://docs.anza.xyz/) toolchain (see `Quasar.toml`).

## Testing

Tests run the built program under [Mollusk](https://github.com/anza-xyz/mollusk) with the
`quasar-test` harness, so build it first:

```bash
quasar build
quasar test
```

The tests in `tests/` send instructions to `target/deploy/*.so` and assert onchain state. No
local validator.

## Usage

Read `src/` and `Quasar.toml`. Compare with the [Anchor](../anchor/) variant in the same example where present.
