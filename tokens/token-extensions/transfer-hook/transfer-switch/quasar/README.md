# Transfer Hook - Transfer Switch (Quasar)

Globally enable or disable transfers.

See also: the [repository catalog](../../../../../README.md).

## Major concepts

- Transfer hook
- Admin switch

## Who can flip a switch

`switch` turns transfers on or off for one wallet, and only the admin may call it. The admin's
public key lives in the program's `admin-config` account. `switch` checks that the `admin_config`
account it is given is that account, at the address derived from the `admin-config` seed and owned
by this program, before it compares the stored admin to the signer.

## Whose switch a transfer checks

A transfer checks the switch of the wallet that owns the source token account. The hook's extra
account list tells Token Extensions to derive the switch address from the `owner` field in the
token account's data, and the hook compares the switch's wallet to that owner. The transfer
authority is not used: it can be a delegate the owner approved, and a delegate's switch says
nothing about the owner. A delegate can move the tokens only while the owner's switch is on.

## Setup

From `tokens/token-extensions/transfer-hook/transfer-switch/quasar/`:

```bash
quasar build
```

Prerequisites: [Quasar](https://quasar-lang.com/docs) CLI and [Agave](https://docs.anza.xyz/) toolchain (see `Quasar.toml`).

## Testing

In-process tests via **Quasar SVM** (`quasar-svm` in `Quasar.toml`):

```bash
cargo test
```

Tests invoke instruction handlers and assert onchain state. No local validator.

## Usage

Read `src/` and `Quasar.toml`. Compare with the [Anchor](../anchor/) variant in the same example where present.
