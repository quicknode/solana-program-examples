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

## Who names the admin

The first `configure_admin` call must be signed by the program's upgrade authority, the wallet that can replace the program's code. The instruction takes the program's `ProgramData` account, which the loader keeps at the address derived from the program's address, and reads the upgrade authority from it. After that, only the current admin can name a new admin.

If the first caller could name the admin, anyone watching for the deploy could call first and control every wallet's switch. A program with no upgrade authority can never have an admin named.

In tests, the test harness has no `ProgramData` account for the program, so the tests add one naming an upgrade authority before calling `configure_admin`.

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

In-process tests via **Mollusk** (`framework = "mollusk"` in `Quasar.toml`). They run the
program that `quasar build` writes to `target/deploy/`, so build first:

```bash
quasar build
quasar test
```

Tests invoke instruction handlers and assert onchain state. No local validator.

## Usage

Read `src/` and `Quasar.toml`. Compare with the [Anchor](../anchor/) variant in the same example where present.
