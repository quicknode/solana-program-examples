# Token Extensions - CPI Guard (Anchor)

> [!NOTE]
> This is the **Anchor v1** copy of this example, on Anchor 1.2.1, the current
> stable Anchor release. Every `anchor` command on this page needs the v1 CLI:
> `avm install 1.2.1 && avm use 1.2.1`. The Anchor v2 version of this example is in
> [`../anchor`](../anchor/).

Enable CPI Guard so certain token actions cannot run inside a CPI context.

See also: the [repository catalog](../../../../README.md).

## Major concepts

- CPI Guard extension
- Transfer restrictions in CPI

## One recipient token account per token

`cpi_transfer` sends one token to a token account the program controls, at the address derived
from the seeds `"pda"` and the token's mint address. A token account holds one token only, so each
token has its own, and `cpi_transfer` works for any number of tokens.

## Setup

From this directory (`tokens/token-extensions/cpi-guard/anchor/`):

```bash
anchor build
```

Prerequisites: [Agave](https://docs.anza.xyz/) CLI (version in `Anchor.toml` `[toolchain]`), [Anchor](https://www.anchor-lang.com/docs).

## Testing

Tests run in-process with [LiteSVM](https://www.anchor-lang.com/docs/testing/litesvm). No local validator.

```bash
anchor test
```

This runs `cargo test` as configured in `Anchor.toml`. Tests call instruction handlers and check onchain state.

## Usage

Read the program `programs/` source and `Anchor.toml` for deployed program IDs. For deployment, use `anchor build && anchor program deploy` against your target cluster.
