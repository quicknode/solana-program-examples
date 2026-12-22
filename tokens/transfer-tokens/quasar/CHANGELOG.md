# Changelog

## [2026-12-18]

### Changed

- Migrated to Quasar 0.2.0 (`0.2.0-release` branch, rev `1515a67`), which builds SBPFv3 with
  Solana CLI 4.x and Rust 1.100. `amount` is now an `Amount` instruction-data struct; the bytes on
  the wire are unchanged (discriminator, then a little-endian `u64`).
- The mint and token accounts are `InterfaceAccount`s: Quasar 0.2.0's IDL build cannot describe
  the classic layouts' `COption` fields. `Program<Token>` still limits every call to classic SPL
  Token.
- Tests moved to `tests/transfer_tokens.rs` on the 0.2.0 `quasar-test` harness (Mollusk), with
  token state packed through `spl-token-interface`.

## [2026-07-22]

### Changed

- Migrated to Quasar 0.1.0 (`0.1.0-release` branch, rev `be60fca`): Quasar.toml
  rewritten to the 0.1.0 schema, `idl-build` feature added, and tests rewritten
  from the direct QuasarSVM harness to `quasar-test` (`#[quasar_test]`
  fixtures, `crate::cpi` instruction builders, `Outcome` assertions with
  token-balance and mint-supply checks). The `quasar-svm`,
  `spl-token-interface`, and `solana-program-pack` dev-dependencies are gone;
  compute-unit prints were dropped pending recalibration under 0.1.0.

## 2026-07-07

Added this changelog. Changes prior to this date were tracked in git history only.
