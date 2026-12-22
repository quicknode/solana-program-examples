# PDA Mint Authority (Anchor)

> [!NOTE]
> This is the **Anchor v1** copy of this example, on Anchor 1.2.2, the current
> stable Anchor release. Every `anchor` command on this page needs the v1 CLI:
> `avm install 1.2.2 && avm use 1.2.2`. The Anchor v2 version of this example is in
> [`../anchor`](../anchor/).

Mint tokens with a PDA as mint authority, so only the program can mint. The program lets any wallet mint any amount: see [Who can mint](../README.md#who-can-mint).

Only the program's upgrade authority can create the token, because the creator chooses its name, symbol and URI for good: see [Who can create the token](../README.md#who-can-create-the-token). `create_token` takes the program's `ProgramData` account as its second account, after `payer`, and fails with `NotUpgradeAuthority` for any other payer.

See also: [Pda Mint Authority overview](../README.md) and the [repository catalog](../../../README.md).

## Major concepts

- PDA mint authority
- CPI mint_to
- Reading the upgrade authority from the program's `ProgramData` account
- Amounts: `mint_token` takes `amount` in **minor units**, the raw integer the token program operates on. Clients convert from major units offchain: 1 token with 9 decimals is `1 * 10^9` minor units. The program never scales amounts onchain.

## Setup

From this directory (`tokens/pda-mint-authority/anchor/`):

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
