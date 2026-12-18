# Changelog

## 2026-12-18

### Changed

- Migrated to Quasar 0.2.0 (`0.2.0-release` branch, rev `5d6adbb`), which builds SBPFv3 with
  Solana CLI 4.x and Rust 1.100. The `create_address_info` instruction, its discriminator (0),
  its accounts, the `address_info` PDA seeds and the `AddressInfo` discriminator (1) are
  unchanged.
- Account layout: Quasar 0.2 stores an account's fields in order in Borsh's encoding, so each
  string (`#[max_len(50)] String`) is a `u32` length followed by its bytes:
  `[disc][house_number][name_len: u32][name][street_len: u32][street][city_len: u32][city]`.
  0.1.0 used a compact layout with all three `u8` lengths in a header before the string bytes.
  The account is nine bytes longer for the same strings. Its length still follows the strings.
- Wire format: instruction data has one size in Quasar 0.2, so each string argument is an
  `ArrayString<50>`: a `u32` length, then all 50 bytes of room (unused bytes zero). The data after
  the discriminator is always 163 bytes, in the same argument order. Shorter data is rejected with
  `InvalidInstructionData`.
- Tests moved to `tests/account_data.rs` on the 0.2.0 `quasar-test` harness (Mollusk). The
  layout test is renamed `create_address_info_stores_the_dynamic_layout` and checks the new
  layout byte by byte.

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
