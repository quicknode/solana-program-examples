# Changelog

## 2026-12-18

### Changed

- Moved to Quasar 0.2.0 (`0.2.0-release` branch, rev `5d6adbb`), which builds with Solana
  CLI 4.x (SBPFv3) and Rust 1.100. The tests moved from `src/tests.rs` to `tests/` and run the
  built program under Mollusk, with the source token account written as Token-2022 state.
- Instruction data, accounts, the ExtraAccountMetaList bytes and the error code (`IsNotCurrentlyTransferring`, 6001) are unchanged. The error enum now lists `AmountTooBig` (6000) first, unused, because Quasar 0.2.0 numbers error variants from 6000 and takes no explicit codes.
- Creating the ExtraAccountMetaList or the counter now also succeeds when someone has already sent lamports to its address: the program tops the account up, allocates and assigns it instead of calling `CreateAccount`, which fails on a funded account.
