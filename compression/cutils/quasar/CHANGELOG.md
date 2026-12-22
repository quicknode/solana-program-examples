# Changelog

## [2026-12-18]

### Changed

- Migrated to Quasar 0.2.0 (`0.2.0-release` branch, rev `1515a67`), which builds SBPFv3 with
  Solana CLI 4.x and Rust 1.100. Both instructions, their discriminators (0 and 1), their
  accounts and the Bubblegum and Account Compression calls are unchanged.
- Wire format: `mint`'s `uri` is a `MintArgs` struct holding an `ArrayString<256>`. Instruction
  data has one size in Quasar 0.2, so it is a `u32` length, then all 256 bytes of room (unused
  bytes zero), where 0.1.0's `String<256, 2>` sent a `u16` length and only the URI's bytes.
  `verify`'s leaf arguments are one `LeafArgs` struct in the same order; their bytes are
  unchanged. The proof is still the remaining accounts, now a `Remaining<UncheckedAccount>`
  field.
- The leaf hash uses `solana-keccak-hasher` (a new dependency), which calls the runtime's
  `sol_keccak256` syscall: Quasar 0.2.0 does not expose it, and the previous hand-declared
  `extern "C"` syscall cannot link on SBPFv3. The `solana-instruction-view` and
  `solana-instruction` dependencies are gone, and so is the `unsafe` account access.
- The calls go through Quasar 0.2.0's `Cpi`, which takes a fixed number of accounts, so
  `src/proof.rs` picks a call of the exact size for each proof length up to 24 nodes. This makes
  the program larger (about 105 KB).
- Quasar 0.2.0 rejects an account that appears twice in an instruction, so a proof node whose
  address repeats another account (for example `11111111111111111111111111111111`, the node of an
  empty leaf) fails with `DuplicateAccount` (custom error 3000).
- The tests file is still a placeholder, now `tests/cutils.rs`: the Bubblegum and Account
  Compression flows are covered by the Anchor version's suite.

## [2026-07-22]

### Changed

- Migrated to Quasar 0.1.0 (`0.1.0-release` branch, rev `be60fca`): Quasar.toml
  rewritten to the 0.1.0 schema and the `idl-build` feature added. The
  previously-floating `quasar-lang` git dependency is now pinned by rev. The
  `quasar-svm` git dev-dependency (and the unused `solana-address` dev-dep) are
  gone, replaced by `quasar-test`; the tests file remains a placeholder (the
  Bubblegum/Account-Compression CPI flows are still covered by the Anchor
  twin's LiteSVM suite) and now points at the `quasar-test` porting path.
- `bubblegum_types::get_asset_id` now calls
  `quasar_lang::pda::try_find_program_address`; 0.1.0 renamed the former
  `based_try_find_program_address`.

## 2026-07-07

Added this changelog. Changes prior to this date were tracked in git history only.
