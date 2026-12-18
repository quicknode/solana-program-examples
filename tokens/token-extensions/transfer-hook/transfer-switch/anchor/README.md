# Transfer Hook - Transfer Switch (Anchor)

> [!NOTE]
> This is the **Anchor v2** copy of this example. Every `anchor` command on this page
> needs the v2 CLI: `cargo install anchor-cli --version 2.0.0-rc.4 --locked` (avm has
> no prebuilt binary for this pre-release). The Anchor v1 version of this example is in
> [`../anchor-v1`](../anchor-v1/).

Enable or disable transfers globally with onchain switch state.

See also: the [repository catalog](../../../../../README.md).

## Major concepts

- Transfer hook
- Admin-controlled switch

## Who names the admin

The first `configure_admin` call must be signed by the program's upgrade authority, the wallet that can replace the program's code. The instruction takes the program's `ProgramData` account, which the loader keeps at the address derived from the program's address, and reads the upgrade authority from it. After that, only the current admin can name a new admin.

If the first caller could name the admin, anyone watching for the deploy could call first and control every wallet's switch. A program with no upgrade authority can never have an admin named.

In tests, LiteSVM deploys programs with no upgrade authority, so the tests write one into the `ProgramData` account before calling `configure_admin`.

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
