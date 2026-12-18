# Transfer SOL (Quasar)

Transfer native SOL via the System Program.

See also: [Transfer Sol overview](../README.md) and the [repository catalog](../../../README.md).

## Major concepts

- System transfer CPI
- Signer-funded lamports
- Direct lamport moves (`transfer_sol_with_program`) require the payer to be owned by this program, enforced by an account constraint, with checked balance math. The payer must also sign, so nobody else can move its SOL

## Setup

From `basics/transfer-sol/quasar/`:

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
