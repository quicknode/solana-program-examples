# Changelog

## 2026-12-22

### Fixed

- Only the program's upgrade authority can set up the rent vault. `init_rent_vault` takes a new
  `program_data` account (after `rent_vault_config`, before `system_program`) and refuses a `payer`
  that is not the upgrade authority with the new error `NotUpgradeAuthority` (6000). Before, the
  first wallet to call after deployment became the vault's authority for good.
  `test_only_the_upgrade_authority_can_set_up_the_rent_vault` has Mallory call first: she is refused, then the upgrade
  authority sets up the vault.

## 2026-12-17

### Fixed

- Only the wallet that set up the rent vault can spend from it. `init_rent_vault` now creates a
  `RentVaultConfig` account that records the caller as the authority, and can be called once.
  `create_new_account` takes a new `authority` signer and the `rent_vault_config` account, and
  refuses any other wallet. Before, any wallet could have the vault pay rent into an account it
  controlled.

## 2026-07-07

Added this changelog. Changes prior to this date were tracked in git history only.
