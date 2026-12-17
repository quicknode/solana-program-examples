# Changelog

## 2026-12-17

### Fixed

- `verify_collection` let any signer verify any NFT into any collection made through this program,
  because the program's shared `authority` account is the update authority of all of them.
  `create_collection` now creates a `collection` account that records the creating wallet, and
  `verify_collection` requires that wallet's signature. Both instructions take the new account.

## 2026-07-07

Added this changelog. Changes prior to this date were tracked in git history only.
