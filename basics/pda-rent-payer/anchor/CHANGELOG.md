# Changelog

## 2026-12-17

### Fixed

- Only the wallet that set up the rent vault can spend from it. `init_rent_vault` now creates a
  `RentVaultConfig` account that records the caller as the authority, and can be called once.
  `create_new_account` takes a new `authority` signer and the `rent_vault_config` account, and
  refuses any other wallet. Before, any wallet could have the vault pay rent into an account it
  controlled.

## 2026-07-07

Added this changelog. Changes prior to this date were tracked in git history only.
