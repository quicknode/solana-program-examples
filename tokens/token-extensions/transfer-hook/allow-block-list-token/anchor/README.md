# Transfer Hook - Allow/Block List (Anchor)

> [!NOTE]
> This is the **Anchor v2** copy of this example. Every `anchor` command on this page
> needs the v2 CLI: `cargo install anchor-cli --version 2.0.0-rc.4 --locked` (avm has
> no prebuilt binary for this pre-release). The Anchor v1 version of this example is in
> [`../anchor-v1`](../anchor-v1/).

Restrict transfers using an onchain allow/block list enforced by a transfer hook program.

See also: [Allow Block List Token overview](../README.md) and the [repository catalog](../../../../../README.md).

## Major concepts

- Transfer hook
- Extra account metas
- List authority

## Who becomes the list authority

`init_config` creates the program's config and records the caller as the list authority, the wallet that decides which wallets are allowed or blocked. The caller must be the program's upgrade authority, the wallet that can replace the program's code. The instruction takes the program's `ProgramData` account, which the loader keeps at the address derived from the program's address, and reads the upgrade authority from it.

If any wallet could call `init_config`, anyone watching for the deploy could call first and control the lists of every token that uses the program. A program with no upgrade authority can never have its config created.

In tests, LiteSVM deploys programs with no upgrade authority, so the tests write one into the `ProgramData` account before calling `init_config`.

## Setup

From this directory (`tokens/token-extensions/transfer-hook/allow-block-list-token/anchor/`):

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
