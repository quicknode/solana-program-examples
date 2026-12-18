# Changelog

## 2026-12-18

### Changed

- Migrated to Quasar 0.2.0 (`0.2.0-release` branch, rev `5d6adbb`), which builds SBPFv3 with
  Solana CLI 4.x and Rust 1.100. The `set_favorites` instruction, its discriminator (0), its
  accounts, the `favorites` PDA seeds and the `Favorites` discriminator (1) are unchanged.
- Account layout: Quasar 0.2 stores `color` (`#[max_len(50)] String`) after a `u32` length, as
  Borsh does, where 0.1.0's `String<50>` used a `u8` length. The account is now
  `[disc(1)] [number(8)] [color length(4)] [color bytes]`, three bytes longer for the same color.
  The account's length still follows the color, and the payer settles the rent after each write.
- Wire format: instruction data has one size in Quasar 0.2, so the color argument is an
  `ArrayString<50>`: a `u32` length, then all 50 bytes of room (unused bytes zero). The data after
  the discriminator is always 62 bytes. Shorter data is rejected with `InvalidInstructionData`.
- Tests moved to `tests/favorites.rs` on the 0.2.0 `quasar-test` harness (Mollusk). The byte-layout
  assertions follow the new `u32` color length.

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
