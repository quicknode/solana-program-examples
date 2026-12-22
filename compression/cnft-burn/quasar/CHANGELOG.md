# Changelog

## [2026-12-18]

### Changed

- Migrated to Quasar 0.2.0 (`0.2.0-release` branch, rev `1515a67`), which builds SBPFv3 with
  Solana CLI 4.x and Rust 1.100. The `burn_cnft` instruction, its discriminator (0), its accounts
  and the Bubblegum Burn call are unchanged.
- The leaf arguments are one `BurnArgs` struct (`root`, `data_hash`, `creator_hash`, `nonce`,
  `index`, in the same order); the bytes on the wire are unchanged. The proof is still the
  remaining accounts, now a `Remaining<UncheckedAccount>` field.
- The Bubblegum call goes through Quasar 0.2.0's `Cpi`, which takes a fixed number of accounts,
  so `src/proof.rs` picks a call of the exact size for each proof length up to 24 nodes. This
  makes the program larger (about 90 KB). The `solana-instruction-view` and `solana-instruction`
  dependencies are gone, and so is the `unsafe` account access.
- Quasar 0.2.0 rejects an account that appears twice in an instruction, so a proof node whose
  address repeats another account (for example `11111111111111111111111111111111`, the System
  Program, which is the node of an empty leaf) fails with `DuplicateAccount` (custom error 3000).
- The tests file is still a placeholder, now `tests/cnft_burn.rs`: the Bubblegum and Account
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

## 2026-07-07

Added this changelog. Changes prior to this date were tracked in git history only.
