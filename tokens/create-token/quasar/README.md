# Create Token (Quasar)

Create a token mint and mint tokens to a token account.

The Anchor variant also creates Metaplex metadata; this Quasar variant focuses on the core SPL Token operations. Quasar's metadata crate is demonstrated in the [nft-operations](../../nft-operations/quasar/) example.

See also: [Create Token overview](../README.md) and the [repository catalog](../../../README.md).

## Major concepts

- `create_token` takes a `decimals` instruction argument and initializes the mint with it (create_account + initialize_mint2 CPIs)
- `mint_tokens` takes `amount` in minor units, the raw integer the token program operates on

## Setup

From `tokens/create-token/quasar/`:

```bash
quasar build
```

Prerequisites: [Quasar](https://quasar-lang.com/docs) CLI and [Agave](https://docs.anza.xyz/) toolchain (see `Quasar.toml`).

## Testing

Tests in `tests/` run the built program under [Mollusk](https://github.com/anza-xyz/mollusk) through `quasar-test`, with classic SPL Token (`Test::spl_token_elf()`) loaded alongside it. Build first, so the tests find `target/deploy/`:

```bash
quasar build
quasar test
```

Tests send instructions to the program and assert onchain state. No local validator.

## Usage

Read `src/` and `Quasar.toml`. Compare with the [Anchor](../anchor/) variant in the same example where present.
