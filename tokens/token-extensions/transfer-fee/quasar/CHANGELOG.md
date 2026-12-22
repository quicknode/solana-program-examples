# Changelog

## 2026-12-18

### Changed

- Moved to Quasar 0.2.0 (`0.2.0-release` branch, rev `1515a67`), which builds SBPFv3 programs with Solana CLI 4.x and Rust 1.100. All four instructions, their discriminators (`0` to `3`), their accounts and the mint `initialize` creates are unchanged.
- Instruction arguments are read from instruction-data structs: `FeeConfig` (`transfer_fee_basis_points: u16`, `maximum_fee: u64`) for `initialize` and `update_fee`, and `TransferArgs` (`amount: u64`, `fee: u64`) for `transfer`. The bytes on the wire are the same: the discriminator, then the fields packed little-endian in that order.
- The Token-2022 calls are built with `quasar_lang::cpi::Cpi` and the mint is created with `quasar_lang::system::create`.
- The Token-2022 program account is `Program<Token2022>` from `quasar-spl`, which replaces the crate's own `Token2022Program` marker type. The program ID is the same.
- `quasar_lang::system::create` also succeeds when the new account's address already holds lamports: it tops the balance up to the rent minimum, then allocates and assigns the account. The 0.1.0 program's raw `CreateAccount` failed in that case.
- Tests moved from `src/tests.rs` to `tests/transfer_fee.rs` on the 0.2.0 `quasar-test` harness (Mollusk), which loads Token-2022 from the `mollusk-svm-programs-token` dev-dependency.

Added this changelog. Changes prior to this date were tracked in git history only.
