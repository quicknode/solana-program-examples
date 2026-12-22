# Changelog

## 2026-12-22

### Fixed

- Only the program's upgrade authority can call `create_token`. Any wallet could call it, so the
  first caller after deployment chose the token's name, symbol and URI for good. The instruction
  now takes the program's `ProgramData` account as its second account, after `payer`, and fails
  with the new `NotUpgradeAuthority` error (6000) unless `payer` is the upgrade authority. Any
  wallet can still mint.

## 2026-07-07

Added this changelog. Changes prior to this date were tracked in git history only.
