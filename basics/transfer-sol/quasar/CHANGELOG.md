# Changelog

## 2026-12-18

### Changed

- Migrated to Quasar 0.2.0 (`0.2.0-release` branch, rev `5d6adbb`), which builds SBPFv3 with
  Solana CLI 4.x and Rust 1.100. Both instructions, their discriminators (0 and 1), their
  accounts, the `amount: u64` argument and the error codes (`PayerNotOwnedByProgram` 6000,
  `InsufficientFunds` 6001, `AmountOverflow` 6002) are unchanged.
- `transfer_sol_with_program` still requires the payer to sign and to be owned by this program,
  checked in that order. Quasar 0.2 can only take lamports out of an `UncheckedAccount` or an
  `Account<K>`, so the payer is now an `UncheckedAccount` with an explicit signature check
  (`MissingRequiredSignature`) instead of a `Signer`. The IDL and the generated instruction
  builder therefore list the payer as an ordinary account: clients mark it as a signer
  themselves.
- Tests moved to `tests/transfer_sol.rs` on the 0.2.0 `quasar-test` harness (Mollusk).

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
