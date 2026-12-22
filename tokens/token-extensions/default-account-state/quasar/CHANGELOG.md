# Changelog

## 2026-12-18

### Changed

- Moved to Quasar 0.2.0 (`0.2.0-release` branch, rev `1515a67`), which builds SBPFv3 programs with Solana CLI 4.x and Rust 1.100. Both instructions, their discriminators (`0` and `1`), their accounts and the mint `initialize` creates are unchanged.
- `update_default_state` reads its `account_state: u8` argument from an `UpdateDefaultStateArgs` instruction-data struct. The bytes on the wire are the same: the discriminator, then the state byte.
- The Token-2022 calls are built with `quasar_lang::cpi::Cpi` and the mint is created with `quasar_lang::system::create`.
- The Token-2022 program account is `Program<Token2022>` from `quasar-spl`, which replaces the crate's own `Token2022Program` marker type. The program ID is the same.
- `quasar_lang::system::create` also succeeds when the new account's address already holds lamports: it tops the balance up to the rent minimum, then allocates and assigns the account. The 0.1.0 program's raw `CreateAccount` failed in that case.
- Tests moved from `src/tests.rs` to `tests/default_account_state.rs` on the 0.2.0 `quasar-test` harness (Mollusk), which loads Token-2022 from the `mollusk-svm-programs-token` dev-dependency.

Added this changelog. Changes prior to this date were tracked in git history only.
