# Changelog

## [2026-12-18]

### Fixed

- `transfer_sol_with_program` moved SOL out of any account this program owns
  without that account's signature, so anyone could take the SOL. The payer
  must now sign. A new test has another wallet try to move the SOL.

## [2026-07-22]

### Changed

- Migrated to Quasar 0.1.0 (`0.1.0-release` branch, rev `be60fca`): Quasar.toml
  rewritten to the 0.1.0 schema, `idl-build` feature and `lib` crate-type added,
  and tests rewritten from the direct QuasarSVM harness to `quasar-test`
  (`#[quasar_test]` fixtures, `crate::cpi` instruction builders, `Outcome`
  assertions such as `has_lamports`). The `quasar-svm` git dev-dependency and
  the generated-client path dev-dependency are gone; program-owned payer /
  recipient accounts are installed with `test.set_account(Account::new(...))`.

## 2026-07-07

Added this changelog. Changes prior to this date were tracked in git history only.
