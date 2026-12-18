# Changelog

## 2026-12-18

### Changed

- Moved to Quasar 0.2.0 (`0.2.0-release` branch, rev `5d6adbb`), which builds SBPFv3 programs with Solana CLI 4.x and Rust 1.100. Both instructions, their discriminators (`0` and `1`), their accounts and the token account `initialize` creates are unchanged.
- The Token-2022 calls are built with `quasar_lang::cpi::Cpi` and the token account is created with `quasar_lang::system::create`.
- The Token-2022 program account is `Program<Token2022>` from `quasar-spl`, which replaces the crate's own `Token2022Program` marker type. The program ID is the same.
- `quasar_lang::system::create` also succeeds when the new account's address already holds lamports: it tops the balance up to the rent minimum, then allocates and assigns the account. The 0.1.0 program's raw `CreateAccount` failed in that case.
- Tests moved from `src/tests.rs` to `tests/memo_transfer.rs` on the 0.2.0 `quasar-test` harness (Mollusk), which loads Token-2022 from the `mollusk-svm-programs-token` dev-dependency. The mint is written with `spl-token-interface`'s base layout.

Added this changelog. Changes prior to this date were tracked in git history only.
