# Token Minter (Quasar)

Mint tokens using the [Classic Token Program](https://solana.com/docs/terminology#token-program).

See also: [Token Minter overview](../README.md) and the [repository catalog](../../../README.md).

## Major concepts

- Mint authority
- Token account init

## Setup

From `tokens/token-minter/quasar/`:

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

The tests in `tests/` send instructions to `target/deploy/*.so` and assert onchain state. The
`create_token` test loads the Metaplex Token Metadata program from the fixture shared with the
Anchor version (`../anchor/tests/fixtures/mpl_token_metadata.so`). No local validator.

## Usage

Read `src/` and `Quasar.toml`. Compare with the [Anchor](../anchor/) variant in the same example where present.
