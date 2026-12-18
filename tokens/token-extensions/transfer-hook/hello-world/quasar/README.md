# Transfer Hook - Hello World (Quasar)

Minimal transfer hook executed on each transfer.

See also: the [repository catalog](../../../../../README.md).

## Major concepts

- Transfer hook
- Extra account meta list

## Setup

From `tokens/token-extensions/transfer-hook/hello-world/quasar/`:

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
