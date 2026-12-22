# Changelog


## [2026-12-18]

### Changed

- Migrated to Quasar 0.2.0 (`0.2.0-release` branch, rev `1515a67`), which builds SBPFv3 with
  Solana CLI 4.x and Rust 1.100. The `mint_nft` instruction, its discriminator (0), its accounts
  and the logged messages are unchanged.
- `quasar-metadata` is the upstream crate again (`quasar-metadata` from the same Quasar rev):
  Quasar 0.2.0 ships it, so the vendored copy at `tokens/quasar-metadata` is gone. The metadata
  and master edition are created with its `init_metadata` and `init_master_edition`, which also
  check that `metadata_account` and `edition_account` are the mint's Metaplex PDAs before
  calling Metaplex.
- Wire format: the arguments are one `NftMetadataArgs` struct with the same field order.
  Instruction data has one size in Quasar 0.2, so `nft_name`, `nft_symbol` and `nft_uri` are
  `ArrayString<32>`, `ArrayString<10>` and `ArrayString<200>`: each a `u32` length, then all of
  its room (unused bytes zero).
- The mint and its token account are created by hand (System Program `create`, then SPL Token
  `InitializeMint2` and `InitializeAccount3`): Quasar 0.2.0's `mint(..)` constraint cannot set a
  freeze authority, and a `token(..)` constraint would run before the mint exists. The accounts
  are the same as before (0 decimals, the payer as mint and freeze authority, the payer's token
  account). Addresses that already hold lamports are now topped up, allocated and assigned
  instead of failing.
- Quasar 0.2.0 has no public logging function, so the program logs through `solana-msg`'s
  `sol_log` (a new dependency).
- Tests moved to `tests/nft_minter.rs` on the 0.2.0 `quasar-test` harness (Mollusk). A new test
  runs the whole `mint_nft` flow against the Metaplex Token Metadata fixture from the Anchor
  version.

## [2026-07-23]

### Changed

- Migrated to Quasar 0.1.0 (`0.1.0-release` branch, rev `be60fca`): Quasar.toml
  rewritten to the 0.1.0 schema, `idl-build` feature and `lib` crate-type added,
  and tests rewritten from the direct QuasarSVM harness to `quasar-test`
  (`#[quasar_test]` fixtures, `Outcome` assertions). The `quasar-svm` git
  dev-dependency is gone; compute-unit assertions were dropped pending
  recalibration under 0.1.0.
- `quasar-metadata` now resolves to the vendored copy at
  `tokens/quasar-metadata` (path dependency): upstream removed the crate
  before the 0.1.0 release with no replacement. See
  `tokens/quasar-metadata/README.md`.
- Tests keep the previous suite's scope: the quasar-test harness ships no
  Metaplex Token Metadata program, so they verify the program loads and that
  the SPL Token mint_to step works, not the full mint_nft metadata flow.

## 2026-07-07

Added this changelog. Changes prior to this date were tracked in git history only.
