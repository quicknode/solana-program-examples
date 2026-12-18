# Changelog

## 2026-12-18

### Changed

- Moved to Quasar 0.2.0 (`0.2.0-release` branch, rev `5d6adbb`), which builds SBPFv3 programs with Solana CLI 4.x and Rust 1.100. Both instructions, their discriminators (`0` and `1`) and their accounts are unchanged.
- Both instructions read their `amount: u64` argument from an `Amount` instruction-data struct. The bytes on the wire are the same: the discriminator, then the amount as a little-endian `u64`.
- The `mint_to` and `transfer_checked` calls are built with `quasar_lang::cpi::Cpi`.
- The Token-2022 program account is `Program<Token2022>` from `quasar-spl`, which replaces the crate's own `Token2022Program` marker type. The program ID is the same.
- Tests moved from `src/tests.rs` to `tests/basics.rs` on the 0.2.0 `quasar-test` harness (Mollusk), which loads Token-2022 from the `mollusk-svm-programs-token` dev-dependency. The mint and token accounts are written with `spl-token-interface`'s base layouts.

Added this changelog. Changes prior to this date were tracked in git history only.
