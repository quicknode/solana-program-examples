# PDA Mint Authority (Quasar)

Mint with a PDA as mint authority, so only the program can mint. The program lets any wallet mint any amount: see [Who can mint](../README.md#who-can-mint).

See also: [Pda Mint Authority overview](../README.md) and the [repository catalog](../../../README.md).

## Major concepts

- PDA mint authority
- mint_to CPI
- `create_mint` takes a `decimals` instruction argument and initializes the mint with it
- `mint_tokens` takes `amount` in minor units, the raw integer the token program operates on

## Setup

From `tokens/pda-mint-authority/quasar/`:

```bash
quasar build
```

Prerequisites: [Quasar](https://quasar-lang.com/docs) CLI and [Agave](https://docs.anza.xyz/) toolchain (see `Quasar.toml`).

## Testing

In-process tests via **Quasar SVM** (`quasar-svm` in `Quasar.toml`):

```bash
cargo test
```

Tests invoke instruction handlers and assert onchain state. No local validator.

## Usage

Read `src/` and `Quasar.toml`. Compare with the [Anchor](../anchor/) variant in the same example where present.
