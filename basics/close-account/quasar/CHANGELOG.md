# Changelog

## 2026-12-18

### Changed

- Migrated to Quasar 0.2.0 (`0.2.0-release` branch, rev `5d6adbb`), which builds SBPFv3 with
  Solana CLI 4.x and Rust 1.100. The instructions, discriminators (0 and 1), accounts, `USER`
  PDA seeds and the `User` discriminator (1) are unchanged, and `close_user` still accepts only
  the signer's own PDA.
- Account layout: Quasar 0.2 stores `name` (`#[max_len(50)] String`) after a `u32` length, as
  Borsh does, where 0.1.0's `String<50>` used a `u8` length. The account is now
  `[disc(1)] [bump(1)] [user(32)] [name length(4)] [name bytes]`, three bytes longer for the same
  name. Its length still follows the name.
- Wire format: instruction data has one size in Quasar 0.2, so `create_user`'s name is an
  `ArrayString<50>`: a `u32` length, then all 50 bytes of room (unused bytes zero), 54 bytes after
  the discriminator. Shorter data is rejected with `InvalidInstructionData`.
- Errors: closing another user's account now fails with the runtime's
  `ProgramError::InvalidSeeds` instead of 0.1.0's `QuasarError::InvalidPda` (custom error 3002).
- `close(to = user)` leaves the closed account with no lamports, no data and the System Program
  as owner, as before.
- Tests moved to `tests/close_account.rs` on the 0.2.0 `quasar-test` harness (Mollusk).

## [2026-07-22]

### Changed

- Migrated to Quasar 0.1.0 (`0.1.0-release` branch, rev `be60fca`): Quasar.toml
  rewritten to the 0.1.0 schema, `idl-build` feature and `lib` crate-type added,
  and tests rewritten from the direct QuasarSVM harness to `quasar-test`
  (`#[quasar_test]` fixtures, `crate::cpi` instruction builders, `Outcome`
  assertions). The `quasar-svm` git dev-dependency is gone; compute-unit
  assertions were dropped pending recalibration under 0.1.0.

## 2026-07-07

Added this changelog. Changes prior to this date were tracked in git history only.
