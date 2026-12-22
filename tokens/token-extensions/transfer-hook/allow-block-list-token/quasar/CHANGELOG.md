# Changelog

## 2026-12-18

### Changed

- Moved to Quasar 0.2.0 (`0.2.0-release` branch, rev `1515a67`), which builds with Solana
  CLI 4.x (SBPFv3) and Rust 1.100. The tests moved from `src/tests.rs` to `tests/` and run the
  built program under Mollusk.
- Instruction data, accounts, account layouts and the custom error codes (6000 to 6004) are unchanged. The arguments are now instruction-data structs (`InitMintArgs`, `InitWalletArgs`, `ChangeModeArgs`, `ExecuteArgs`) with the same bytes on the wire. `init_wallet` reads `allowed` as a Borsh `bool`: a byte other than 0 or 1 fails with `InvalidInstructionData`.
- Creating the mint, the config, the ExtraAccountMetaList or a wallet entry now also succeeds when someone has already sent lamports to its address: the program tops the account up, allocates and assigns it instead of calling `CreateAccount`, which fails on a funded account.
- `attach_to_mint` no longer builds an unused first copy of its TransferHookUpdate data; the data it sends is unchanged.
