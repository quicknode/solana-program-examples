# Transfer Hook - Transfer Cost (Anchor)

> [!NOTE]
> This is the **Anchor v1** copy of this example, on Anchor 1.2.1, the current
> stable Anchor release. Every `anchor` command on this page needs the v1 CLI:
> `avm install 1.2.1 && avm use 1.2.1`. The Anchor v2 version of this example is in
> [`../anchor`](../anchor/).

Charge an additional fee on each transfer via hook logic.

See also: the [repository catalog](../../../../../README.md).

## Major concepts

- Transfer hook
- Fee collection on transfer

## Which transfers the hook charges

Every holder of a token that uses this hook approves the hook's `delegate` account to spend their
wrapped SOL, and the hook uses that approval to collect the fee. The hook charges only when both
of these hold:

- The source token account's `transferring` flag is set, which the Token Extensions program does
  for the length of its call into a transfer hook.
- The mint being transferred names this program as its transfer hook.

The second check matters because the flag does not say which hook is being called. Without it,
another mint's hook program could call this one during its own transfer and charge a wallet that
never sent this token.

## Setup

From this directory (`tokens/token-extensions/transfer-hook/transfer-cost/anchor/`):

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
