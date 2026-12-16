# Realloc (Anchor)

> [!NOTE]
> This is the **Anchor v2** copy of this example. Every `anchor` command on this page
> needs the v2 CLI: `cargo install anchor-cli --version 2.0.0-rc.4 --locked` (avm has
> no prebuilt binary for this pre-release). The Anchor v1 version of this example is in
> [`../anchor-v1`](../anchor-v1/).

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

From this directory (`basics/resizing-accounts/anchor/`):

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
