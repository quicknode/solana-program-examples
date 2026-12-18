# NFT Minter (Quasar)

Mint an NFT from inside your program.

See also: [Nft Minter overview](../README.md) and the [repository catalog](../../../README.md).

## Major concepts

- NFT mint
- Metadata CPI

## Setup

From `nft/minter/quasar/`:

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
`mint_nft` test loads the Metaplex Token Metadata program from the fixture shared with the Anchor
version (`../anchor/tests/fixtures/mpl_token_metadata.so`). No local validator.

## Usage

Read `src/` and `Quasar.toml`. Compare with the [Anchor](../anchor/) variant in the same example where present.
