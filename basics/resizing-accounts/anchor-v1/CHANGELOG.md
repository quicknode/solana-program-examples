# Changelog

## 2026-12-16

### Fixed

- `update` accepted any signer for any message account, so anyone could overwrite another wallet's
  message and, by shrinking it, collect the rent that wallet had paid. The message account now
  stores an `authority`, the wallet that created it, and `update` requires that wallet's signature.
  The account layout gains 32 bytes for the authority, and the `update` account `payer` is renamed
  `authority`.

## 2026-07-07

Added this changelog. Changes prior to this date were tracked in git history only.
