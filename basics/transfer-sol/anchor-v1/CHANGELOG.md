# Changelog

## [2026-12-18]

### Fixed

- `transfer_sol_with_program` moved SOL out of any account this program owns
  without that account's signature, so anyone could take the SOL. The payer
  must now sign. A new test has another wallet try to move the SOL.

## 2026-07-07

Added this changelog. Changes prior to this date were tracked in git history only.
