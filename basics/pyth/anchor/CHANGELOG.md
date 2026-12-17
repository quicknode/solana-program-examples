# Changelog

## 2026-12-17

### Fixed

- `read_price` refuses a price update whose verification level is not `Full`. It read partially
  verified updates, which anyone can post with fewer guardian signatures than a quorum. New error
  `PriceUpdateNotFullyVerified`.

## 2026-09-24

### Changed

- Renamed the `#[program]` module from `anchor_test` to `pythexample`, matching
  the crate and the Anchor v1 copy, so the generated IDL is named after the
  program.

## 2026-07-07

Added this changelog. Changes prior to this date were tracked in git history only.
