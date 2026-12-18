# Rent (Quasar)

Compute account size and minimum rent-exempt [lamports](https://solana.com/docs/terminology#lamport).

See also: [Rent overview](../README.md) and the [repository catalog](../../../README.md).

## Major concepts

- Rent-exempt balance
- Space planning

## Setup

From `basics/rent/quasar/`:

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
