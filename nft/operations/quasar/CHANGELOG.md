# Changelog

## [2026-12-18]

### Changed

- Migrated to Quasar 0.2.0 (`0.2.0-release` branch, rev `1515a67`), which builds SBPFv3 with
  Solana CLI 4.x and Rust 1.100. The three instructions, their discriminators (0, 1 and 2), their
  accounts, the `authority` and `collection` seeds, the `Collection` layout and the logged
  messages are unchanged.
- `quasar-metadata` is the upstream crate again (`quasar-metadata` from the same Quasar rev):
  Quasar 0.2.0 ships it, so the vendored copy at `tokens/quasar-metadata` is gone. The master
  edition and `verify_collection` use its `create_master_edition_v3` and
  `verify_sized_collection_item`; the latter now marks the collection metadata writable, so the
  hand-built verification CPI is gone. Metadata creation stays hand-built, since the helper still
  cannot encode creators, a collection reference or collection details.
- Wire format: `create_collection` and `mint_nft` take one `MetadataArgs` struct with the same
  field order. Instruction data has one size in Quasar 0.2, so `name`, `symbol` and `uri` are
  `ArrayString<32>`, `ArrayString<10>` and `ArrayString<200>`: each a `u32` length, then all of
  its room (unused bytes zero).
- The mints and their token accounts are created by hand (System Program `create`, then SPL
  Token `InitializeMint2` and `InitializeAccount3`): Quasar 0.2.0's `mint(..)` constraint cannot
  set a freeze authority, and a `token(..)` constraint would run before the mint exists. The
  accounts are the same as before (0 decimals, the `authority` PDA as mint and freeze authority,
  the caller's token account). Addresses that already hold lamports are now topped up, allocated
  and assigned instead of failing.
- Errors: a wallet that did not create the collection now gets Quasar 0.2's `HasOne` (custom error
  3004) from `verify_collection` instead of 0.1.0's `HasOneMismatch` (3005). A wrong `collection`
  or `authority` address fails with `ProgramError::InvalidSeeds`.
- Quasar 0.2.0 has no public logging function, so the program logs through `solana-msg`'s
  `sol_log` (a new dependency).
- Tests moved to `tests/nft_operations.rs` on the 0.2.0 `quasar-test` harness (Mollusk), still
  against the Metaplex Token Metadata fixture from the Anchor twin.

## [2026-12-17]

### Fixed

- `verify_collection` let any signer verify any NFT into any collection made through this program,
  because the program's shared `authority` account is the update authority of all of them.
  `create_collection` now creates a `collection` account that records the creating wallet, and
  `verify_collection` requires that wallet's signature. Both instructions take the new account.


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
- Instruction handlers import `Seed` from `quasar_lang::cpi` — 0.1.0 removed
  it from the prelude.
- Tests keep loading the Metaplex Token Metadata fixture shared with the
  Anchor twin (`../anchor/tests/fixtures/mpl_token_metadata.so`) and still
  cover the full collection lifecycle: create_collection, mint_nft,
  verify_collection.

## 2026-07-07

Added this changelog. Changes prior to this date were tracked in git history only.
