# Solana Token Extensions - Multiple Extensions (Anchor)

> [!NOTE]
> This is the **Anchor v1** copy of this example, on Anchor 1.2.1, the current
> stable Anchor release. Every `anchor` command on this page needs the v1 CLI:
> `avm install 1.2.1 && avm use 1.2.1`. The Anchor v2 version of this example is in
> [`../anchor`](../anchor/).

A Solana mint can carry several [Token Extensions](https://solana.com/docs/tokens/extensions) at once. This program creates one mint with two: **MintCloseAuthority**, which lets the payer close the mint and reclaim its rent once its supply is zero, and **NonTransferable**, which keeps every token it mints in the account it was minted to.

See also: the [repository catalog](../../../../README.md).

## Major concepts

- **Sizing the mint for every extension.** The mint account is created with room for the base mint plus each extension's type-length-value entry: 165 bytes, 1 account-type byte, 36 bytes for MintCloseAuthority and 4 for NonTransferable, 206 in all.
- **Order of initialization.** Each extension is initialized by its own CPI to the Token Extensions program, and every extension must be initialized before the mint itself (`InitializeMint2`). Once the mint is initialized, these extensions can no longer be added.
- The `initialize` instruction handler does all of this in one transaction, with the payer as mint authority, freeze authority and close authority.

## Setup

From this directory (`tokens/token-extensions/multiple-extensions/anchor-v1/`):

```bash
anchor build
```

Prerequisites: [Agave](https://docs.anza.xyz/) CLI (version in `Anchor.toml` `[toolchain]`), [Anchor](https://www.anchor-lang.com/docs).

## Testing

Tests run in-process with [LiteSVM](https://www.anchor-lang.com/docs/testing/litesvm). No local validator.

```bash
anchor test
```

This runs `cargo test` as configured in `Anchor.toml`. The test creates the mint, checks its size and both extensions, then shows a transfer of its tokens failing.

## Usage

Read the program `programs/` source and `Anchor.toml` for deployed program IDs. For deployment, use `anchor build && anchor program deploy` against your target cluster.
