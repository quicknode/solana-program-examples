# Solana Token Swap AMM (Anchor)

> [!NOTE]
> This is the **Anchor v2** copy of this example. Every `anchor` command on this page
> needs the v2 CLI: `cargo install anchor-cli --version 2.0.0-rc.4 --locked` (avm has
> no prebuilt binary for this pre-release). The Anchor v1 version of this example is in
> [`../anchor-v1`](../anchor-v1/).

A constant-product AMM (automated market maker) on Solana: create pools, deposit liquidity, swap with slippage guards, and withdraw. This is the exchange design behind Solana venues like Raydium and Orca.

See also: [Token Swap overview](../README.md) and the [repository catalog](../../../README.md).

## Major concepts

- Liquidity pool PDA
- LP tokens and swap invariant
- See [finance/token-swap/README.md](../README.md) for the full walkthrough

## Setup

From this directory (`finance/token-swap/anchor/`):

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

## FAQ

### How does an AMM work on Solana?

An automated market maker replaces the order book with a liquidity pool: anyone can open a pool with `initialize_pool`, which takes the creator's first deposit of both tokens and so sets the pool's opening price; later providers add to it with `deposit_liquidity`, and traders trade against it with `swap_tokens`. Prices come from the constant-product invariant on the pool's balances, and liquidity providers earn a share of trading fees. Solana exchanges like Raydium and Orca use this design.

### How is slippage handled?

`swap_tokens` takes a `min_output_amount` guard: if the pool's balances move so the trade would return less than that minimum, the transaction fails instead of filling at a worse price.

`deposit_liquidity` takes `minimum_lp_tokens_out`, which protects a deposit whose two amounts are both quoted at the pool's current ratio. Quote both amounts at that ratio rather than passing one side as a loose upper bound: a loose side is spent at whatever ratio the pool holds when the deposit lands, and the LP minimum does not stop that (see [`deposit_liquidity`](../README.md#deposit_liquidity)).

### Where is the full walkthrough for this example?

The example-level [Token Swap overview](../README.md) covers the pool math, LP tokens, and lifecycle; this page covers the Anchor build and test commands. The arithmetic has [Kani](https://github.com/model-checking/kani) model checks in [`../kani-proofs/`](../kani-proofs/), and the handlers have [Lean](https://lean-lang.org/) proofs in [`lean-proofs/`](lean-proofs/).
