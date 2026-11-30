# Counter: Solana Pinocchio

Counter written using the Pinocchio framework, with only the Solana toolchain.

> Pinocchio leaves every account check to you, so this version is here for comparison with the [Anchor v1](../anchor-v1), [Anchor v2](../anchor) and [Quasar](../quasar) versions of the same program. Write your own programs in one of those; see [Which framework should I use?](../../../README.md#which-framework-should-i-use-to-write-a-solana-program).

## Setup

1. Build the [program](https://solana.com/docs/terminology#program): `cargo build-sbf --manifest-path=./program/Cargo.toml`
2. Run the Rust + LiteSVM tests: `cargo test --manifest-path=./program/Cargo.toml`

Rebuild the program after every change before re-running the tests: the tests embed the `.so` at compile time, so a stale binary silently tests old code.

## Debugging

1. Start a test validator: `solana-test-validator`
2. Listen to program logs: `solana config set -ul && solana logs`
