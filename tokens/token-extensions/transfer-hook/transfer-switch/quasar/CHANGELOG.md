# Changelog

## 2026-12-18

### Changed

- Moved to Quasar 0.2.0 (`0.2.0-release` branch, rev `1515a67`), which builds with Solana
  CLI 4.x (SBPFv3) and Rust 1.100. The tests moved from `src/tests.rs` to `tests/` and run the
  built program under Mollusk, with the source token account written as Token-2022 state through `spl-token-interface`.
- Instruction data, accounts, account layouts and error codes are unchanged. The `switch` argument is now a `SwitchArgs { on: u8 }` instruction-data struct, with the same byte on the wire.
- Creating the admin config, the ExtraAccountMetaList or a wallet switch now also succeeds when someone has already sent lamports to its address: the program tops the account up, allocates and assigns it instead of calling `CreateAccount`, which fails on a funded account.
