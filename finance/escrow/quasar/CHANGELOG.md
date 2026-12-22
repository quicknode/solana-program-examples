# Changelog

## 2026-12-18

### Changed

- Migrated to Quasar 0.2.0 (`0.2.0-release` branch, rev `1515a67`), which builds SBPFv3 with
  Solana CLI 4.x and Rust 1.100. The instructions, discriminators (0, 1, 2), account order,
  instruction data bytes, offer seeds and `Offer` layout are unchanged. The arguments are now
  the `MakeOfferArgs` and `TakeOfferArgs` instruction-data structs.
- The offer is a `Pda<Account<Offer>>` checked with `seeds(maker, offer.id(), bump = offer.bump())`
  (the stored bump) in place of `address = Offer::seeds(..)`.
- The mints and token accounts are `InterfaceAccount`s: Quasar 0.2.0's IDL build cannot describe
  the classic layouts' `COption` fields. `Program<Token>` still limits every call to classic SPL
  Token; the program still takes Classic Token Program tokens only.
- Quasar 0.2.0's `quasar-spl` has no `transfer_checked`, so `src/transfer_checked.rs` builds SPL
  Token's `TransferChecked` call by hand (same instruction as before). The vault is checked again
  (`reload()`) after that call, before it is closed.
- Framework error codes a client sees changed: a mismatched `has_one` is now `Error::HasOne`
  (3004, was `HasOneMismatch`, 3005); an offer not at its seeds' address is now
  `ProgramError::InvalidSeeds` (was `InvalidPda`, 3002); the same mint passed as both tokens is now
  `Error::DuplicateAccount` (3000, was the runtime's `AccountBorrowFailed`); a failed
  `check(offer.receive() > 0)` is now `Error::Constraint` (3005, was `ConstraintViolation`, 3004).
  `ZeroAmount` (6000) and `OfferTermsChanged` (6001) are unchanged.
- Tests moved from `src/tests.rs` to `tests/escrow.rs` on the 0.2.0 `quasar-test` harness
  (Mollusk), with token state packed through `spl-token-interface`. All 14 tests kept.

## Unreleased (2026-11-10)

### Added

- Tests run the three wrong-account attacks on `take_offer`, and each
  asserts that no token moves. Each is refused with
  `QuasarError::HasOneMismatch` (3005).
  `test_take_offer_rejects_taker_account_as_maker_token_account_b`: the
  taker names a second TSLAx account of their own as the maker's, refused by
  `has_one(maker_token_account_b)`.
  `test_take_offer_rejects_vault_of_another_offer`: with two of the maker's
  offers open, the taker takes the first and names the second's vault,
  refused by `has_one(vault)`.
  `test_take_offer_rejects_worthless_token_mint_b`: the taker pays in a mint
  they created, refused by `has_one(token_mint_b)`.

## [Unreleased, 2026-10-05]

### Changed

- The tests tell the book's story the way the book does: token A is
  `USDC_MINT`, minted at 6 decimals, token B is `TSLAX_MINT` at 8, and the
  maker offers 250 USDC (`USDC_OFFERED`, 250,000,000 minor units) for 1 TSLAx
  (`TSLAX_WANTED`, 100,000,000 minor units), which the taker takes. Both start
  with 1,000 USDC, and the taker also holds 1 TSLAx, so the take leaves the
  taker at 1,250 USDC. The switched-offer tests
  re-make the offer at 1 USDC for the same 1 TSLAx, and at the same 250 USDC
  for 2 TSLAx. The take test asserts both sides' balances in both tokens. The substituted-mint, substituted-vault and non-maker-cancel tests
  assert `QuasarError::HasOneMismatch` (3005), so every refusal test asserts
  its error code.

## [2026-10-04]

### Fixed

- `take_offer` takes two arguments the taker signs, `minimum_token_a_out`
  and `maximum_token_b_in`, and refuses the take with `OfferTermsChanged`
  (error 6001) before any token moves if the vault holds less token A or the
  offer's `receive` is more than those bounds. An offer's address is its
  maker and `id`, so a maker could cancel an offer and re-make the same `id`
  at worse terms while a taker's transaction was in flight, and the
  transaction would trade at the new terms.
  `test_take_offer_rejects_switched_offer` and
  `test_take_offer_rejects_switched_offer_wanting_more_token_b` run that
  switch.

## [2026-09-29]

### Changed

- `make_offer` refuses an offer with zero tokens on either side (`ZeroAmount`).
  An offer of a token for a different amount of itself was already refused
  before the handler runs, because both mint slots would hold the same
  account and loading it twice fails with `AccountBorrowFailed`; a test now
  pins that.

## [2026-07-22]

### Changed

- Migrated to Quasar 0.1.0 (`0.1.0-release` branch, rev `be60fca`): Quasar.toml
  rewritten to the 0.1.0 schema, `idl-build` feature and `lib` crate-type added,
  and tests rewritten from the direct QuasarSVM harness to `quasar-test`
  (`#[quasar_test]` fixtures, `crate::cpi` instruction builders, `Outcome`
  assertions). The `quasar-svm` git dev-dependency is gone; compute-unit
  assertions were dropped pending recalibration under 0.1.0. Program-source
  fix for 0.1.0: `Seed` is no longer in the prelude, so `take_offer.rs` and
  `cancel_offer.rs` now import it from `quasar_lang::cpi`.

## 2026-07-07

Added this changelog. Changes prior to this date were tracked in git history only.
