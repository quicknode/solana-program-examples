# Transfer SOL (Anchor)

> [!NOTE]
> This is the **Anchor v1** copy of this example, on Anchor 1.2.2, the current
> stable Anchor release. Every `anchor` command on this page needs the v1 CLI:
> `avm install 1.2.2 && avm use 1.2.2`. The Anchor v2 version of this example is in
> [`../anchor`](../anchor/).

Transfer native SOL between accounts using the System Program.

See also: [Transfer Sol overview](../README.md) and the [repository catalog](../../../README.md).

## Major concepts

- System Program transfer
- Signer-funded lamport movement
- Direct lamport moves (`transfer_sol_with_program`) take SOL from an account this program owns. That account must sign, so nobody else can move its SOL

## Setup

From this directory (`basics/transfer-sol/anchor/`):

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
