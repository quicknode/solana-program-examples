# Realloc (Quasar)

Grow or shrink account data when storage needs change.

See also: [Realloc overview](../README.md) and the [repository catalog](../../../README.md).

## Major concepts

- Account reallocation
- Rent on resize

## Who can update a message

`initialize` stores the wallet that paid for the message account as its `authority`. `update`
requires that wallet to sign: it pays the extra rent when the message grows and receives the freed
rent when the message shrinks.

## Setup

From `basics/resizing-accounts/quasar/`:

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
