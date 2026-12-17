# Transfer Hook - Transfer Switch (Anchor)

> [!NOTE]
> This is the **Anchor v1** copy of this example, on Anchor 1.2.1, the current
> stable Anchor release. Every `anchor` command on this page needs the v1 CLI:
> `avm install 1.2.1 && avm use 1.2.1`. The Anchor v2 version of this example is in
> [`../anchor`](../anchor/).

Enable or disable transfers globally with onchain switch state.

See also: the [repository catalog](../../../../../README.md).

## Major concepts

- Transfer hook
- Admin-controlled switch

## Whose switch a transfer checks

A transfer checks the switch of the wallet that owns the source token account. The hook's extra
account list tells Token Extensions to derive the switch address from the `owner` field in the
token account's data, and the hook compares the switch's wallet to that owner. The transfer
authority is not used: it can be a delegate the owner approved, and a delegate's switch says
nothing about the owner. A delegate can move the tokens only while the owner's switch is on.

## Setup

From this directory (`tokens/token-extensions/transfer-hook/transfer-switch/anchor/`):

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
