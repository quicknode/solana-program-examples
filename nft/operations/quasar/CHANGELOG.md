# Changelog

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
