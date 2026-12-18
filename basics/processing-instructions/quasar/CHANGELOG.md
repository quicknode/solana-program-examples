# Changelog

## 2026-12-18

### Changed

- Migrated to Quasar 0.2.0 (`0.2.0-release` branch, rev `5d6adbb`), which builds SBPFv3 with
  Solana CLI 4.x and Rust 1.100. The `go_to_park` instruction, its discriminator (0), its account
  and the logged messages are unchanged.
- Wire format: instruction data has one size in Quasar 0.2, so the name is now an
  `ArrayString<50>`: a `u32` length, then all 50 bytes of room (unused bytes zero). The data after
  the discriminator is always 58 bytes (`height`, then the name), where 0.1.0 sent only the name's
  own bytes after its length. Clients must pad the name to 50 bytes; shorter data is rejected with
  `InvalidInstructionData`.
- Quasar 0.2.0 has no public logging function, so the program logs through `solana-msg`'s
  `sol_log` (a new dependency).
- Tests moved to `tests/processing_instructions.rs` on the 0.2.0 `quasar-test` harness (Mollusk).

## [2026-07-22]

### Changed

- Migrated to Quasar 0.1.0 (`0.1.0-release` branch, rev `be60fca`): Quasar.toml
  rewritten to the 0.1.0 schema, `idl-build` feature and `lib` crate-type added,
  and tests rewritten from the direct QuasarSVM harness to `quasar-test`
  (`#[quasar_test]` fixtures, `crate::cpi` instruction builders, `Outcome`
  assertions). The `quasar-svm` git dev-dependency is gone; the hand-built
  wire-format instruction encoding in tests was replaced by the generated
  `GoToParkInstruction` builder.

## 2026-07-07

Added this changelog. Changes prior to this date were tracked in git history only.
