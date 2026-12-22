# Transfer Hook - Allow/Block List (Anchor)

> [!NOTE]
> This is the **Anchor v1** copy of this example, on Anchor 1.2.2, the current
> stable Anchor release. Every `anchor` command on this page needs the v1 CLI:
> `avm install 1.2.2 && avm use 1.2.2`. The Anchor v2 version of this example is in
> [`../anchor`](../anchor/).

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
