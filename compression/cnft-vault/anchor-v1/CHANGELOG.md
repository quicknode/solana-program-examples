# Changelog

## [2026-12-18]

### Fixed

- `initialize_vault` made the first wallet to call it the vault's authority, so
  anyone could call it before the deployer and control every cNFT later sent to
  the vault. It now takes the program's `ProgramData` account and must be
  signed by the program's upgrade authority; any other signer fails with
  `VaultError::NotUpgradeAuthority`. A new test has another wallet call first.

## 2026-07-07

Added this changelog. Changes prior to this date were tracked in git history only.
