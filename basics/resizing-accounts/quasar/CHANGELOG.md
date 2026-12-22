# Changelog

## 2026-12-18

### Changed

- Migrated to Quasar 0.2.0 (`0.2.0-release` branch, rev `1515a67`), which builds SBPFv3 with
  Solana CLI 4.x and Rust 1.100. The `initialize` and `update` instructions, their
  discriminators (0 and 1), their accounts, the `MessageAccount` discriminator (1) and the
  authority check on `update` are unchanged. The account's length still follows the message, and
  the payer (on `initialize`) or the authority (on `update`) settles the rent after each write.
- `update` declares `realloc(payer = authority)` instead of relying on `set_inner` to resize.
- Account layout: Quasar 0.2 stores `message` (`#[max_len(1024)] String`) after a `u32` length,
  as Borsh does, where 0.1.0's `String<1024, 2>` used a `u16` length. The account is now
  `[disc(1)] [authority(32)] [message length(4)] [message bytes]`, two bytes longer for the same
  message.
- Wire format: instruction data has one size in Quasar 0.2, so the message argument of both
  instructions is an `ArrayString<1024>`: a `u32` length, then all 1024 bytes of room (unused
  bytes zero), 1028 bytes after the discriminator. Every `initialize` is then about 1,330 bytes,
  past the 1,232-byte limit of legacy and v0 transactions, so clients must send it as a v1
  transaction. (0.1.0 sent only the message's bytes, so a legacy transaction could carry a
  message of up to about 928 bytes.) Shorter data is rejected with `InvalidInstructionData`.
- Errors: an update by another wallet now fails with Quasar 0.2's `HasOne` (custom error 3004)
  instead of 0.1.0's `HasOneMismatch` (custom error 3005).
- Tests moved to `tests/resizing_accounts.rs` on the 0.2.0 `quasar-test` harness (Mollusk). They
  also check that the account holds exactly its rent-exempt balance after each write.

## 2026-12-16

### Fixed

- `update` accepted any signer for any message account, so anyone could overwrite another wallet's
  message and, by shrinking it, collect the rent that wallet had paid. The message account now
  stores an `authority`, the wallet that created it, and `update` requires that wallet's signature.
  The account layout gains 32 bytes for the authority, and the `update` account `payer` is renamed
  `authority`.

## [2026-07-22]

### Changed

- Migrated to Quasar 0.1.0 (`0.1.0-release` branch, rev `be60fca`): Quasar.toml
  rewritten to the 0.1.0 schema, `idl-build` feature and `lib` crate-type added,
  and tests rewritten from the direct QuasarSVM harness to `quasar-test`
  (`#[quasar_test]` fixtures, `crate::cpi` instruction builders, `Outcome`
  assertions). The `quasar-svm` git dev-dependency is gone. The message field
  and instruction args changed from `String<1024>` to `String<1024, 2>`:
  zeropod 0.3.3 enforces at compile time that the capacity fits the length
  prefix, so a 1024-byte string needs a 2-byte (u16) prefix — the account and
  instruction wire layout now carries a u16 LE length instead of u8. The
  update test now also verifies the realloc'd account contents.

## 2026-07-07

Added this changelog. Changes prior to this date were tracked in git history only.
