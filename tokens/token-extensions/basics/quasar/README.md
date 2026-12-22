# Token Extensions - Basics (Quasar)

Mint and transfer with the [Token Extensions Program](https://solana.com/docs/terminology#token-extensions-program).

See also: the [repository catalog](../../../../README.md).

## Major concepts

- Extension mints
- Token Extensions CPI

## Setup

From `tokens/token-extensions/basics/quasar/`:

```bash
quasar build
```

Prerequisites: [Quasar](https://quasar-lang.com/docs) CLI and [Agave](https://docs.anza.xyz/) toolchain (see `Quasar.toml`).

## Testing

Tests in `tests/` run the built program under [Mollusk](https://github.com/anza-xyz/mollusk) through `quasar-test`, with Token-2022 (from `mollusk-svm-programs-token`) loaded alongside it. Build first, so the tests find `target/deploy/`:

```bash
quasar build
quasar test
```

Tests send instructions to the program and assert onchain state. No local validator.

## Usage

Read `src/` and `Quasar.toml`. Compare with the [Anchor](../anchor/) variant in the same example where present.
