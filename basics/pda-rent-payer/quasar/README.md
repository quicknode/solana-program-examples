# PDA Rent Payer (Quasar)

A [PDA](https://solana.com/docs/terminology#program-derived-address-pda) pays [rent](https://solana.com/docs/terminology#rent) when creating another account.

See also: [Pda Rent Payer overview](../README.md) and the [repository catalog](../../../README.md).

## Major concepts

- PDA signer
- Rent payer pattern

## Who can set up the vault

Only the program's upgrade authority can call `init_rent_vault`, which records the caller as the one wallet that may spend from the vault. That wallet already controls the program's code, so this trusts nobody new. Otherwise the first wallet to call after deployment would own the vault for good. The instruction's accounts are `payer`, `rent_vault`, `rent_vault_config`, `program_data` (the program's `ProgramData` account, which stores the upgrade authority) and `system_program`. Any other caller is refused with `NotUpgradeAuthority`, which `only_the_upgrade_authority_can_set_up_the_rent_vault` checks.

## Setup

From `basics/pda-rent-payer/quasar/`:

```bash
quasar build
```

Prerequisites: [Quasar](https://quasar-lang.com/docs) CLI and [Agave](https://docs.anza.xyz/) toolchain (see `Quasar.toml`).

## Testing

Tests run the built program under [Mollusk](https://github.com/anza-xyz/mollusk) with the
`quasar-test` harness, so build it first:

```bash
quasar build
quasar test
```

The tests in `tests/` send instructions to `target/deploy/*.so` and assert onchain state. No
local validator.

## Usage

Read `src/` and `Quasar.toml`. Compare with the [Anchor](../anchor/) variant in the same example where present.
