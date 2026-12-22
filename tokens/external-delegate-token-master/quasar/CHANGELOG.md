# Changelog

## [2026-12-18]

### Changed

- Migrated to Quasar 0.2.0 (`0.2.0-release` branch, rev `1515a67`), which builds SBPFv3 with
  Solana CLI 4.x and Rust 1.100. The four instructions, their discriminators (0 to 3), their
  accounts, the `UserAccount` layout, the user PDA seeds and the error codes (6000 and 6001) are
  unchanged.
- The arguments are instruction-data structs (`EthereumAddress`, `SignedTransfer` with `amount`
  then `signature`, and `Amount`); the bytes on the wire are unchanged.
- The mint and token accounts are `InterfaceAccount`s: Quasar 0.2.0's IDL build cannot describe
  the classic layouts' `COption` fields. `Program<Token>` still limits every call to classic SPL
  Token.
- Quasar 0.2.0's `quasar_spl::token` has no `transfer_checked`, so the program builds the SPL
  Token `TransferChecked` call itself; the call is the same.
- Public key recovery goes through `solana-secp256k1-recover` (a new dependency) instead of an
  `unsafe` call to the raw syscall; Quasar 0.2.0 does not expose either syscall. The program no
  longer depends on `solana-define-syscall` or `solana-instruction`.
- Tests moved to `tests/external_delegate_token_master.rs` on the 0.2.0 `quasar-test` harness
  (Mollusk), with token state packed through `spl-token-interface`.

## [2026-07-22]

### Changed

- Migrated to Quasar 0.1.0 (`0.1.0-release` branch, rev `be60fca`): Quasar.toml
  rewritten to the 0.1.0 schema, `idl-build` feature added, and tests rewritten
  from the direct QuasarSVM harness to `quasar-test` (`#[quasar_test]`
  fixtures, `crate::cpi` instruction builders, `Outcome` assertions, typed
  `test.read::<UserAccount>` state checks). The `quasar-svm`,
  `spl-token-interface`, and `solana-program-pack` dev-dependencies are gone
  (libsecp256k1 stays for the Ethereum-signature path); compute-unit prints
  were dropped pending recalibration under 0.1.0.
- `Seed` is now imported from `quasar_lang::cpi`; 0.1.0 removed it from the
  prelude.

## 2026-07-07

Added this changelog. Changes prior to this date were tracked in git history only.
