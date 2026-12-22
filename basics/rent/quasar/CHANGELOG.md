# Changelog

## 2026-12-18

### Changed

- Migrated to Quasar 0.2.0 (`0.2.0-release` branch, rev `1515a67`), which builds SBPFv3 with
  Solana CLI 4.x and Rust 1.100. The `create_system_account` instruction, its discriminator (0),
  its accounts, the logged messages and the size of the account it creates are unchanged.
- The arguments are now one `AddressData` struct, as in the Anchor version, with the same field
  order (`name`, then `address`).
- Wire format: instruction data has one size in Quasar 0.2, so `name` and `address` are each an
  `ArrayString<50>`: a `u32` length, then all 50 bytes of room (unused bytes zero). The data after
  the discriminator is always 108 bytes. Shorter data is rejected with `InvalidInstructionData`.
- The account is created with `quasar_lang::system::create`, which reads the rent itself. It
  sends the same `create_account` call for an account with no lamports; an account that already
  holds lamports is now topped up, allocated and assigned instead of failing.
- Quasar 0.2.0 has no public logging function, so the program logs through `solana-msg`'s
  `sol_log` (a new dependency).
- Tests moved to `tests/rent.rs` on the 0.2.0 `quasar-test` harness (Mollusk).

## [2026-07-22]

### Changed

- Migrated to Quasar 0.1.0 (`0.1.0-release` branch, rev `be60fca`): Quasar.toml
  rewritten to the 0.1.0 schema, `idl-build` feature and `lib` crate-type added,
  and tests rewritten from the direct QuasarSVM harness to `quasar-test`
  (`#[quasar_test]` fixtures, the generated `CreateSystemAccountInstruction`
  builder, `Outcome` assertions). The `quasar-svm` git dev-dependency is gone;
  the hand-built wire-format instruction encoding in tests was replaced by the
  generated builder.

## 2026-07-07

Added this changelog. Changes prior to this date were tracked in git history only.
