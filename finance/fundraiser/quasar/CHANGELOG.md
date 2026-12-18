# Changelog

## 2026-12-18

### Changed

- Migrated to Quasar 0.2.0 (`0.2.0-release` branch, rev `5d6adbb`), which builds SBPFv3 with
  Solana CLI 4.x and Rust 1.100. The instructions, discriminators (0 to 5), account order,
  instruction data bytes, seeds, error codes 6000 to 6012, and the `Fundraiser` and
  `Contribution` layouts are unchanged (no strings, so no length prefixes moved). The arguments
  are now the `InitializeFundraiserArgs` and `ContributeArgs` instruction-data structs.
- The fundraiser and contribution accounts are `Pda<Account<..>>`s checked with `seeds(..)` and
  their stored bumps, in place of `address = X::seeds(..)`; the fundraiser signs with the seeds
  and bump it stores (`fundraiser.signer()`).
- The mint and token accounts are `InterfaceAccount`s: Quasar 0.2.0's IDL build cannot describe
  the classic layouts' `COption` fields. `Program<Token>` still limits every call to classic SPL
  Token; the program still takes Classic Token Program tokens only.
- Quasar 0.2.0's `quasar-spl` has no `transfer_checked`, so `src/transfer_checked.rs` builds SPL
  Token's `TransferChecked` call by hand (same instruction as before). The vault is checked again
  (`reload()`) after each such call, before its balance is read or it is closed.
- Framework errors a client sees changed: a mismatched `has_one` is now `Error::HasOne` (3004,
  was `HasOneMismatch`, 3005); an account not at its seeds' address is now
  `ProgramError::InvalidSeeds` (was `InvalidPda`, 3002); a refund to a token account the
  contributor does not own is now `token::Error::Authority` (3101, was `InvalidAccountData`); a
  closed contribution account passed to `refund` is now `Error::DataLength` (3002, was
  `IllegalOwner`); and `initialize_fundraiser` on a fundraiser that still exists now fails in the
  System Program with `AccountAlreadyInUse` (`Custom(0)`, was `AccountAlreadyInitialized`).
- Tests moved from `src/tests.rs` to `tests/fundraiser.rs` on the 0.2.0 `quasar-test` harness
  (Mollusk), with token state packed through `spl-token-interface` and the clock set by rewriting
  the Clock sysvar account. All 32 tests kept.

## [2026-10-04]

### Fixed

- `initialize_fundraiser` accepted any nonzero target and `contribute` any
  nonzero amount, where the Anchor versions require a target of at least
  `MIN_AMOUNT_TO_RAISE` (3) major units of the raised token and a contribution
  of at least one major unit (`10^decimals` minor units). The Quasar version
  now enforces both: a smaller target fails with `InvalidAmount`, and a
  smaller contribution, zero included, fails with the new
  `ContributionTooSmall` error. `initialize_rejects_target_below_minimum` and
  `contribute_below_one_major_unit_fails` try one minor unit under each
  minimum. The tests' mint now has 2 decimals, so one major unit is 100 minor
  units.

## [2026-10-03]

### Changed

- The per-contributor account is `Contribution`, closed by
  `close_contribution`. The handler named `close_contributor` closed the
  account recording one contributor's contributions, not the contributor, so
  it is now `close_contribution` (account constraints
  `CloseContributionAccountConstraints`). The account struct `Contributor` is
  now `Contribution`, its handler field `contributor_account` is
  `contribution`, and its PDA seed prefix is `"contribution"` instead of
  `"contributor"`. The Fundraiser's `open_contributor_accounts` count is
  `open_contributions`, and the error `ContributorAccountsOpen` is
  `ContributionsOpen`. No behavior changes.

## [2026-10-01]

### Fixed

- A Contributor account could outlive its fundraiser and count toward the
  next one. `check_contributions` closed the Fundraiser account while the
  Contributor accounts derived from its address stayed open, so the maker
  could initialize a new fundraiser at the same address and `refund` would pay
  a leftover account's old amount out of the new contributors' tokens.
  `check_contributions` now sets a new `claimed` flag and leaves the Fundraiser
  and vault open, and the Fundraiser counts `open_contributor_accounts`.

### Added

- `close_fundraiser` (discriminator 5): closes the vault and the Fundraiser
  once no Contributor account is open (`ContributorAccountsOpen`), and on an
  unclaimed fundraiser only after the deadline, with the target missed and
  every contribution refunded (`FundraiserNotEnded`, `TargetMet`, the new
  `RefundsOutstanding`). Any tokens left in the vault go to the maker.
- `FundraiserClaimed`: `contribute` and `check_contributions` refuse a claimed
  fundraiser.

### Changed

- `close_contributor` requires the fundraiser to be claimed
  (`FundraiserNotClaimed`, replacing `FundraiserStillOpen`).
- `refund` and `close_contributor` no longer require the contributor's
  signature, so the maker can close every Contributor account. `refund`
  checks that the destination token account belongs to the contributor.
  `quasar build` reports P006 (instruction missing signer) for both; that is
  intended.

## [2026-09-28]

### Changed

- Renamed from Token Fundraiser to Fundraiser. The example moved from
  `finance/token-fundraiser` to `finance/fundraiser`, and the crate is now
  `quasar-fundraiser`. The program's behavior is unchanged.

## [2026-09-14]

### Added

- `close_contributor` (discriminator 4): a contributor closes their Contributor
  account once the fundraiser is gone, taking back its rent. A successful raise
  closed the vault and the Fundraiser account but left every Contributor
  account open, and `refund`, their only other closer, runs only on a failed
  raise, so the rent was stuck. The handler's one check is that the passed
  fundraiser account is not owned by this program, else the new
  `FundraiserStillOpen` error. Two tests cover the rent returning after a claim
  and the refusal while the fundraiser exists.

## [2026-07-22]

### Changed

- Migrated to Quasar 0.1.0 (`0.1.0-release` branch, rev `be60fca`): Quasar.toml
  rewritten to the 0.1.0 schema, `idl-build` feature and `lib` crate-type added,
  and tests rewritten from the QuasarSVM harness + generated-client path
  dev-dependency to `quasar-test` (`#[quasar_test]` fixtures, `crate::cpi`
  instruction builders, `Outcome` assertions, `test.warp_to_timestamp` for the
  deadline scenarios). The `quasar-svm` git dev-dependency and the
  `quasar-token-fundraiser-client` path dev-dependency are gone. Program-source
  fix for 0.1.0: `Seed` is no longer in the prelude, so
  `check_contributions.rs` and `refund.rs` now import it from
  `quasar_lang::cpi`.

## 2026-07-07

Added this changelog. Changes prior to this date were tracked in git history only.
