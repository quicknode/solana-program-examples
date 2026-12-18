# Changelog

## 2026-12-18

### Changed

- Migrated both programs to Quasar 0.2.0 (`0.2.0-release` branch, rev `5d6adbb`), which builds
  SBPFv3 with Solana CLI 4.x and Rust 1.100. The instructions, discriminators, accounts, program
  IDs, the lever's `power` PDA seeds and the `PowerStatus` layout (`[disc = 1][is_on: u8]`) are
  unchanged.
- Wire format: instruction data has one size in Quasar 0.2, so the `name` argument of the lever's
  `switch_power` and of the hand's `pull_lever` is an `ArrayString<50>`: a `u32` length, then all
  50 bytes of room (unused bytes zero), 54 bytes after the discriminator. 0.1.0 sent a `u8` length
  and only the name's own bytes. The hand now sends the lever this 55-byte `switch_power` payload.
  Shorter data is rejected with `InvalidInstructionData`.
- The hand's `Program<LeverProgram>` checks that the account is executable but, in Quasar 0.2, no
  longer compares its address with the lever's ID. The CPI still goes only to the lever's ID, and
  the runtime fails it unless the lever program is among the instruction's accounts.
- Quasar 0.2.0 has no public logging function, so both programs log through `solana-msg`'s
  `sol_log` (a new dependency).
- Tests moved to `lever/tests/lever.rs` and `hand/tests/hand.rs` on the 0.2.0 `quasar-test`
  harness (Mollusk). The hand tests load the lever from `../lever/target/deploy/quasar_lever.so`.

## [2026-07-22]

### Changed

- Migrated to Quasar 0.1.0 (`0.1.0-release` branch, rev `be60fca`): Quasar.toml
  rewritten to the 0.1.0 schema, `idl-build` feature and `lib` crate-type added,
  and tests rewritten from the direct QuasarSVM harness to `quasar-test`
  (`#[quasar_test]` fixtures, `crate::cpi` instruction builders, `Outcome`
  assertions). The `quasar-svm` git dev-dependency is gone; compute-unit
  assertions were dropped pending recalibration under 0.1.0.

## 2026-07-07

Added this changelog. Changes prior to this date were tracked in git history only.
