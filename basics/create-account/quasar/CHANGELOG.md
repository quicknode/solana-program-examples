# Changelog

## 2026-12-18

### Changed

- Migrated to Quasar 0.2.0 (`0.2.0-release` branch, rev `1515a67`), which builds SBPFv3 with
  Solana CLI 4.x and Rust 1.100. The `create_system_account` instruction, its discriminator (0)
  and its accounts are unchanged.
- The account is created with `quasar_lang::system::create`, which reads the rent itself. It
  sends the same `create_account` call for an account with no lamports. Unlike the bare
  `create_account` call, it also accepts an account that already holds lamports: it tops it up to
  the rent-exempt minimum and allocates and assigns it, where the old program failed.
- Tests moved to `tests/create_account.rs` on the 0.2.0 `quasar-test` harness (Mollusk).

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
