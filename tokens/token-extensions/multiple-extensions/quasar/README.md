# Solana Token Extensions - Multiple Extensions (Quasar)

A Solana mint can carry several [Token Extensions](https://solana.com/docs/tokens/extensions) at once. This program creates one mint with two: **MintCloseAuthority**, which lets the payer close the mint and reclaim its rent once its supply is zero, and **NonTransferable**, which keeps every token it mints in the account it was minted to.

See also: the [repository catalog](../../../../README.md).

## Major concepts

- **Sizing the mint for every extension.** The mint account is created with room for the base mint plus each extension's type-length-value entry: 165 bytes, 1 account-type byte, 36 bytes for MintCloseAuthority and 4 for NonTransferable, 206 in all.
- **Order of initialization.** Each extension is initialized by its own CPI to the Token Extensions program, and every extension must be initialized before the mint itself (`InitializeMint2`). Once the mint is initialized, these extensions can no longer be added.
- The `initialize` instruction handler does all of this in one transaction, with the payer as mint authority, freeze authority and close authority.

## Setup

From `tokens/token-extensions/multiple-extensions/quasar/`:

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

The test creates the mint and checks its size and the layout of both extensions. No local validator.

## Usage

Read `src/` and `Quasar.toml`. Compare with the [Anchor v2](../anchor/) and [Anchor v1](../anchor-v1/) variants.
