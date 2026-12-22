# Changelog

## 2026-12-18

### Changed

- Moved to Quasar 0.2.0 (`0.2.0-release` branch, rev `1515a67`), which builds with Solana
  CLI 4.x (SBPFv3) and Rust 1.100. The tests moved from `src/tests.rs` to `tests/` and run the
  built program under Mollusk, with mints and token accounts written as Token-2022 state through `spl-token-interface`.
- Instruction data, accounts, account layouts and the custom error codes (6000 and 6001) are unchanged.
- Creating the ExtraAccountMetaList, the allow list or an allowed wallet account now also succeeds when someone has already sent lamports to its address: the program tops the account up, allocates and assigns it instead of calling `CreateAccount`, which fails on a funded account.
