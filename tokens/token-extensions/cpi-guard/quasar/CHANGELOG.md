# Changelog

## 2026-12-18

### Changed

- Moved to Quasar 0.2.0 (`0.2.0-release` branch, rev `1515a67`), which builds SBPFv3 programs with Solana CLI 4.x and Rust 1.100. The instruction, its discriminator (`0`) and its accounts are unchanged.
- The `transfer_checked` call is built with `quasar_lang::cpi::Cpi`.
- The Token-2022 program account is `Program<Token2022>` from `quasar-spl`, which replaces the crate's own `Token2022Program` marker type. The program ID is the same.
- Tests moved from `src/tests.rs` to `tests/cpi_guard.rs` on the 0.2.0 `quasar-test` harness (Mollusk), which loads Token-2022 from the `mollusk-svm-programs-token` dev-dependency. The mint and token accounts are written with `spl-token-interface`'s base layouts.

Added this changelog. Changes prior to this date were tracked in git history only.
