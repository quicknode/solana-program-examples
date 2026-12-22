# Changelog


## [2026-12-18]

### Changed

- Migrated to Quasar 0.2.0 (`0.2.0-release` branch, rev `1515a67`), which builds SBPFv3 with
  Solana CLI 4.x and Rust 1.100. Both instructions, their discriminators (0 and 1) and their
  accounts are unchanged.
- `quasar-metadata` is the upstream crate again (`quasar-metadata` from the same Quasar rev):
  Quasar 0.2.0 ships it, so the vendored copy at `tokens/quasar-metadata` is gone. The metadata
  account is created with its `init_metadata`, which also checks that `metadata_account` is the
  mint's metadata PDA before calling Metaplex.
- Wire format: `create_token`'s arguments are one `TokenMetadataArgs` struct with the same field
  order. Instruction data has one size in Quasar 0.2, so `token_name`, `token_symbol` and
  `token_uri` are `ArrayString<32>`, `ArrayString<10>` and `ArrayString<200>`: each a `u32`
  length, then all of its room (unused bytes zero). `mint_token`'s `amount` is an `Amount`
  struct; its bytes are unchanged.
- `create_token` creates the mint by hand (System Program `create`, then SPL Token
  `InitializeMint2`), because Quasar 0.2.0's `mint(..)` constraint cannot set a freeze authority.
  The mint is the same: 9 decimals, the payer as mint authority and freeze authority. An address
  that already holds lamports is now topped up, allocated and assigned instead of failing.
- The mint and token accounts in `mint_token` are `InterfaceAccount`s: Quasar 0.2.0's IDL build
  cannot describe the classic layouts' `COption` fields. `Program<Token>` still limits every call
  to classic SPL Token.
- Quasar 0.2.0 has no public logging function, so the program logs through `solana-msg`'s
  `sol_log` (a new dependency). The messages are unchanged.
- Tests moved to `tests/token_minter.rs` on the 0.2.0 `quasar-test` harness (Mollusk). A new test
  covers `create_token` with the Metaplex Token Metadata fixture from the Anchor version.

## [2026-07-23]

### Changed

- Migrated to Quasar 0.1.0 (`0.1.0-release` branch, rev `be60fca`): Quasar.toml
  rewritten to the 0.1.0 schema, `idl-build` feature and `lib` crate-type added,
  and tests rewritten from the direct QuasarSVM harness to `quasar-test`
  (`#[quasar_test]` fixtures, `crate::cpi` instruction builders, `Outcome`
  assertions). The `quasar-svm` git dev-dependency is gone; compute-unit
  assertions were dropped pending recalibration under 0.1.0.
- `quasar-metadata` now resolves to the vendored copy at
  `tokens/quasar-metadata` (path dependency): upstream removed the crate
  before the 0.1.0 release with no replacement. See
  `tokens/quasar-metadata/README.md`.
- Tests still exercise `mint_token` only: the quasar-test harness ships no
  Metaplex Token Metadata program, so `create_token` (metadata CPI) remains
  untestable in-SVM, matching the previous suite.

## 2026-07-07

Added this changelog. Changes prior to this date were tracked in git history only.
