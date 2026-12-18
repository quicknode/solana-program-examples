# Realloc (Anchor)

> [!NOTE]
> This is the **Anchor v1** copy of this example, on Anchor 1.2.1, the current
> stable Anchor release. Every `anchor` command on this page needs the v1 CLI:
> `avm install 1.2.1 && avm use 1.2.1`. The Anchor v2 version of this example is in
> [`../anchor`](../anchor/).

Grow or shrink account data when variable-length storage is required.

See also: [Realloc overview](../README.md) and the [repository catalog](../../../README.md).

## Major concepts

- Account reallocation
- Rent adjustment on size change

## Who can update a message

`initialize` stores the wallet that paid for the message account as its `authority`. `update`
requires that wallet to sign: it pays the extra rent when the message grows and receives the freed
rent when the message shrinks.

## Setup

From this directory (`basics/resizing-accounts/anchor-v1/`):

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
