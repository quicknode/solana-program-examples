# Transfer Hook - Allow/Block List (Quasar)

Allow/block list enforced by a transfer hook program.

See also: [Allow Block List Token overview](../README.md) and the [repository catalog](../../../../../README.md).

## Major concepts

- Transfer hook
- List authority

## Who becomes the list authority

`init_config` creates the program's config and records the caller as the list authority, the wallet that decides which wallets are allowed or blocked. The caller must be the program's upgrade authority, the wallet that can replace the program's code. The instruction takes the program's `ProgramData` account, which the loader keeps at the address derived from the program's address, and reads the upgrade authority from it.

If any wallet could call `init_config`, anyone watching for the deploy could call first and control the lists of every token that uses the program. A program with no upgrade authority can never have its config created.

In tests, the test harness has no `ProgramData` account for the program, so the tests add one naming an upgrade authority.

## Removing a wallet

`remove_wallet` closes a wallet entry and sends its SOL to the list authority. The accounts of this
version carry no type tag, so the handler checks that the account it closes is owned by the program,
is the size of a wallet entry, and is at the address derived from the wallet it stores. It refuses
anything else, such as the config or a mint's ExtraAccountMetaList.

## Setup

From `tokens/token-extensions/transfer-hook/allow-block-list-token/quasar/`:

```bash
quasar build
```

Prerequisites: [Quasar](https://quasar-lang.com/docs) CLI and [Agave](https://docs.anza.xyz/) toolchain (see `Quasar.toml`).

## Testing

In-process tests via **Mollusk** (`framework = "mollusk"` in `Quasar.toml`). They run the
program that `quasar build` writes to `target/deploy/`, so build first:

```bash
quasar build
quasar test
```

Tests invoke instruction handlers and assert onchain state. No local validator.

## Usage

Read `src/` and `Quasar.toml`. Compare with the [Anchor](../anchor/) variant in the same example where present.
