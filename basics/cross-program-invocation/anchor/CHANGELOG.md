# Changelog

## 2026-12-23

- The hand program takes the lever's `power` account as an `UncheckedAccount` and passes it to the
  lever program without deserializing it. It was a writable `BorshAccount`, which made the hand
  program write to an account it does not own. LiteSVM 0.18.3 and later reject that write
  (`ExternalAccountDataModified`), so both hand tests failed there.
- New test: Mallory passes a wallet in place of the power account, and the lever program refuses it
  with `IllegalOwner`.

## 2026-07-07

Added this changelog. Changes prior to this date were tracked in git history only.
