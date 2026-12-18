# Changelog

## 2026-12-18

### Changed

- Moved to Quasar 0.2.0 (`0.2.0-release` branch, rev `5d6adbb`), which builds with Solana
  CLI 4.x (SBPFv3) and Rust 1.100. The tests moved from `src/tests.rs` to `tests/` and run the
  built program under Mollusk, with Token-2022 loaded from `mollusk-svm-programs-token`.
- Instruction data and accounts are unchanged: the same 8-byte discriminators, then the same
  arguments.
- Creating the mint or the ExtraAccountMetaList now also succeeds when someone has already sent
  lamports to its address: the program tops the account up, allocates and assigns it instead of
  calling `CreateAccount`, which fails on a funded account.

### Added

- `transfer_checked_runs_the_hook`: an end-to-end test in which Token-2022 itself calls the hook
  during `transfer_checked`, with the 8-byte Execute discriminator.
