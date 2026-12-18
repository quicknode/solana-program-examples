# PDA Mint Authority (Quasar)

Mint with a PDA as mint authority, so only the program can mint. The program lets any wallet mint any amount: see [Who can mint](../README.md#who-can-mint).

Only the program's upgrade authority can create the token, because the creator chooses its decimals for good: see [Who can create the token](../README.md#who-can-create-the-token). `create_mint` takes the program's `ProgramData` account as its second account, after `payer`, and fails with `NotUpgradeAuthority` for any other payer.

See also: [Pda Mint Authority overview](../README.md) and the [repository catalog](../../../README.md).

## Major concepts

- PDA mint authority
- mint_to CPI
- Reading the upgrade authority from the program's `ProgramData` account
- `create_mint` takes a `decimals` instruction argument and initializes the mint with it
- `mint_tokens` takes `amount` in minor units, the raw integer the token program operates on

## Setup

From `tokens/pda-mint-authority/quasar/`:

```bash
quasar build
```

Prerequisites: [Quasar](https://quasar-lang.com/docs) CLI and [Agave](https://docs.anza.xyz/) toolchain (see `Quasar.toml`).

## Testing

Tests in `tests/` run the built program under [Mollusk](https://github.com/anza-xyz/mollusk) through `quasar-test`, with classic SPL Token (`Test::spl_token_elf()`) loaded alongside it. Build first, so the tests find `target/deploy/`:

```bash
quasar build
quasar test
```

Tests send instructions to the program and assert onchain state. No local validator.

## Usage

Read `src/` and `Quasar.toml`. Compare with the [Anchor](../anchor/) variant in the same example where present.
