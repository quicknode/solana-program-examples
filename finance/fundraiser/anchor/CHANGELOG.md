# Changelog

## 2026-12-18

- `initialize_fundraiser` refuses a token with the Token Extensions transfer fee extension (new error `TransferFeeNotSupported`). The program accepted any Token Extensions token, and with a transfer fee the vault receives less than the amount the program records, so its records would exceed what it holds. `initialize_fundraiser` now fails when the token to raise has the extension. Tested by `test_initialize_fundraiser_refuses_a_token_with_a_transfer_fee`; a Token Extensions token without the extension is still accepted.

## 2026-12-10

### Fixed

- **`check_contributions` accepted any mint.** It took `mint_to_raise` without checking it against the fundraiser's mint, unlike `contribute`, `refund` and `close_fundraiser`. Once the target was met, the maker could pass another mint, with the fundraiser PDA's associated token account for that mint as `vault`: the fundraiser was marked claimed while the real vault kept every contribution. `mint_to_raise` now has `#[account(address = fundraiser.mint_to_raise)]`, and `test_check_contributions_with_another_mint_fails` runs the attack and asserts it fails with Anchor's `ConstraintAddress` (2012), leaves the fundraiser unclaimed and the vault full, and that the real claim still pays out.

## 2026-12-09

- `initialize_fundraiser` creates the vault with `init_if_needed` instead of `init`. The vault is the fundraiser PDA's associated token account, and the fundraiser PDA comes only from the maker's public key, so anyone could create the vault first; `init` then stopped that maker from ever raising that mint, because only this program can close the vault, in `close_fundraiser`, which needs a fundraiser to exist. `test_initialize_fundraiser_when_vault_already_exists` creates the vault first, then opens, funds and claims the fundraiser.

## 2026-10-07

### Changed

- **Two refusal tests now assert their error code instead of any failure.** `test_stale_contribution_cannot_refund_from_next_raise` asserts that the stale refund fails with the runtime's `UninitializedAccount` (`InstructionError::UninitializedAccount`, which Anchor 2 returns for an empty account address): the first-raise Contribution account was closed, so its address is empty and Anchor refuses it before the handler runs. `test_reinitialize_with_open_contributions_fails` asserts that `initialize_fundraiser` fails with the System Program's `AccountAlreadyInUse` (custom error 0): the claimed fundraiser still occupies the PDA, so `init` cannot allocate it. No program changes.

## 2026-10-03

### Changed

- **The per-contributor account is `Contribution`, closed by `close_contribution`.** The handler named `close_contributor` closed the account recording one contributor's contributions, not the contributor, so it is now `close_contribution` (account constraints `CloseContributionAccountConstraints`). The account struct `Contributor` is now `Contribution`, its handler field `contributor_account` is `contribution`, and its PDA seed prefix is `"contribution"` instead of `"contributor"`. The Fundraiser's `open_contributor_accounts` count is `open_contributions`, and the error `ContributorAccountsOpen` is `ContributionsOpen`. The `contributor` account (the contributor's wallet) keeps its name. No behavior changes.

## 2026-10-01

### Fixed

- **A contributor account could outlive its fundraiser and count toward the next one.** `check_contributions` closed the Fundraiser account while the Contributor accounts, derived from its address, stayed open. The maker could then initialize a new fundraiser at the same address, and a leftover Contributor account would count as a contribution to it: `refund` would pay its old amount out of the new contributors' tokens. `check_contributions` now pays out the vault and sets a new `claimed` flag instead of closing anything, and the Fundraiser keeps a new `open_contributor_accounts` count. `close_fundraiser` closes a claimed fundraiser once that count is zero (else the new `ContributorAccountsOpen` error), so no Contributor account survives into the next raise. `test_stale_contributor_account_cannot_refund_from_next_raise`, `test_reinitialize_with_open_contributor_accounts_fails` and `test_close_fundraiser_with_open_contributor_accounts_fails` cover it.

### Changed

- `close_contributor` requires the fundraiser to be claimed (`FundraiserNotClaimed`, replacing `FundraiserStillOpen`) rather than gone, and decrements `open_contributor_accounts`.
- `refund` and `close_contributor` no longer require the contributor's signature. The tokens and rent still go only to the contributor, and anyone can send either, so the maker can refund or close every Contributor account without waiting on any contributor.
- `contribute` and `check_contributions` refuse a claimed fundraiser with the new `FundraiserClaimed` error.
- Program errors are public (`pub use error::*`) so the tests assert each failure's specific error code.

### Removed

- The per-contributor cap (`MAX_CONTRIBUTION_PERCENTAGE`, `PERCENTAGE_SCALER`, and the `ContributionTooBig` and `MaximumContributionsReached` errors). It limited each wallet, and a wallet costs nothing to create, so it did not stop one person funding most of a raise.

## 2026-09-28

- **Renamed from Token Fundraiser to Fundraiser.** The example moved from `finance/token-fundraiser` to `finance/fundraiser`: contributors receive no token, only a refund if the target is missed, so "Token" described something the program does not do. The program, its accounts, its instruction handlers and its tests are unchanged.

## 2026-09-14

### Added

- `close_contributor`: a contributor closes their Contributor account once the
  fundraiser is gone, taking back its rent. A successful raise closed the vault
  and the Fundraiser account but left every Contributor account open, and
  `refund`, their only other closer, runs only on a failed raise, so the rent
  was stuck. The handler's one check is that the passed fundraiser account is
  not owned by this program, else the new `FundraiserStillOpen` error. Two
  tests cover the rent returning after a claim and the refusal while the
  fundraiser exists.

## 2026-07-07

Added this changelog. Changes prior to this date were tracked in git history only.
