# Changelog

## 2026-12-23

- Anyone can create a market, and a pair of tokens can have many. `initialize_market` takes a new first argument `market_id: u64`, and the market's address is derived from the seeds `"market"`, the underlying token, the quote token, the admin's address and `market_id` (little-endian). Before, the address came from the two tokens only, so there was one market per pair, and only the program's upgrade authority could create it. The `Market` account stores the new `market_id` field after `admin`, which makes it 8 bytes longer; every instruction that checks the market's address or signs as the market uses the stored `admin` and `market_id`. `initialize_market` no longer takes the `ProgramData` account, and the error `NotUpgradeAuthority` (code 6012, the last one) is removed, so the other codes are unchanged. Addresses derived from the market's address (the two vaults and every option) are derived as before. Clients must pass `market_id`, drop the `ProgramData` account and derive the market's address from the new seeds; markets created by the earlier build are at addresses this build does not accept. The test `test_only_the_upgrade_authority_can_create_a_market` is replaced by `test_two_wallets_each_create_a_market_for_the_same_pair`, `test_a_market_cannot_be_created_at_another_wallets_address`, `test_one_wallet_creates_a_second_market_for_the_same_pair`, `test_creating_the_same_market_twice_is_refused` and `test_admin_of_one_market_cannot_collect_the_fees_of_another`.

## 2026-12-22

- Remove the `spl-token` and `spl-associated-token-account` dependencies from the program's `Cargo.toml`. Nothing used them. A comment said they were there to turn on `spl-token`'s `no-entrypoint` feature for the copy `anchor-spl` pulls in, but `anchor-spl` 2.0.0-rc.4 does not depend on either crate, and the tests' `solana-kite` already turns that feature on for its own copy. Cargo 1.100 warned about both as unused. No change to the program or its tests.
- Only the program's upgrade authority can create a market (new error `NotUpgradeAuthority`, code 6012, added at the end of the error enum so the other codes are unchanged). `initialize_market` could be called by anyone, and there is one market per pair of tokens, so the first caller chose the admin and the fee for the pair for good. `initialize_market` now takes the program's `ProgramData` account, placed after `quote_vault` and before `token_program`, and fails unless `admin` is the upgrade authority stored there. Clients must pass the new account. Tested by `test_only_the_upgrade_authority_can_create_a_market`.

## 2026-12-18

- `initialize_market` refuses a token with the Token Extensions transfer fee extension (new error `TransferFeeNotSupported`). The program accepted any Token Extensions token, and with a transfer fee a vault receives less than the amount the program records, so its records would exceed what it holds. `initialize_market` now fails when either token has the extension. Tested by `test_initialize_market_refuses_a_token_with_a_transfer_fee`; a Token Extensions token without the extension is still accepted.

## Unreleased, 2026-10-07

`buy_option` takes an `OptionTerms` argument, the terms the buyer read from
the option, and refuses the purchase with the new error `OptionTermsChanged`
unless the option still has exactly those terms (kind, `underlying_amount`,
`strike_amount`, `premium` and `expiry`). Without it a writer could cancel an
option and write a new one at the same address (the same `id`) at a higher
premium, on fewer shares or with a sooner expiry while a purchase was on its
way, the switched-offer attack the escrow's `take_offer` already refuses. New
tests `test_buy_option_refuses_a_switched_option` (four switches, each
refused with nothing moved) and `test_buy_option_succeeds_when_the_terms_match`.
The suite's `buy_option` helper passes the option's current terms, and
`buy_option_with_terms` passes the terms a buyer saw earlier.

`write_option`, `cancel_option` and `reclaim_collateral` create the writer's
underlying associated token account if it does not exist, at the writer's
expense, as `collect_proceeds` already did; `cancel_option` and
`reclaim_collateral` take the associated token and system programs for it.
A put writer who has never held the underlying could not write, cancel or
reclaim before. For an account that exists, the mint and authority
constraints are unchanged. New tests
`test_put_writer_without_an_underlying_account_writes_and_reclaims` and
`test_put_writer_without_an_underlying_account_writes_and_cancels` start
Carol with no NVDAx account (the new `person_without_underlying_account`
helper) and pin her rent and token balances to the minor unit.

The `Market` doc comment names the `*_owed` fields instead of the old
`*_locked` names.

## Unreleased, 2026-10-05

The venue's fee rounds up: `split_premium` takes the ceiling of
`premium * fee_bps / 10_000` and pays the writer the premium minus the fee,
so the venue, not the writer, takes the rounding minor unit on a premium that
is not a multiple of the rate. The walkthrough's premiums (25 and 20 USDC at
1%) are multiples of the rate, so their fees (0.25 and 0.20 USDC) are the
same either way. New test `test_fee_rounds_up_and_the_writer_takes_the_remainder`
buys a 10.000001 USDC option and checks a fee of 0.100001 USDC and 9.90 USDC
to the writer. The Kani harness `proof_premium_split_conserves_the_premium`
checks the exact ceiling, and its unit tests the rounded cases, including a
one-minor-unit premium that rounds entirely into the fee at the highest rate.
NVDAx is minted with 8 decimals in the suite, as the real token is, and USDC
with 6: 5 NVDAx is 500,000,000 minor units; every USDC amount is unchanged.

## Unreleased, 2026-10-04

The LiteSVM suite asserts the error code of every refusal
(`assert_fails_with` for the program's errors, `assert_fails_with_anchor_error`
for Anchor's constraint errors) instead of only that the transaction failed;
the `errors` module is public so it can. Two refusals that had been passing as
duplicate transactions, the second fee sweep and a stranger's second exercise
attempt, now reach the handler on a fresh blockhash and fail for the rule under
test. New test
`test_reclaim_collateral_after_expiry_returns_the_strike_to_the_put_writer`
follows the put from purchase to expiry and reclaim.
`test_writer_cannot_buy_their_own_option` asserts
`ConstraintDuplicateMutableAccount`, the Anchor check that refuses the
purchase. The suite sends transactions through LiteSVM directly and reads the
metadata back, so the purchase tests count the token transfers a buy makes:
two with a fee, one without. The Kani crate gains
`proof_collect_fees_pays_only_the_fees_owed`.

## 2026-10-03

An option now stores `underlying_amount` and `strike_amount`, the two amounts
that change hands on exercise, instead of `contracts`, `underlying_per_contract`
and `strike_per_contract`, which the program only ever multiplied together. The
same change applies to the `OptionTerms` that `write_option` takes. Settlement
does no arithmetic: the collateral, the exercise payment and the proceeds are
each one of the two stored amounts, and `contract_math` loses `underlying_total`
and `strike_total`. With no multiplication left, nothing can overflow at write
time, so the test that wrote a lot whose collateral overflowed is gone. The
option account is 8 bytes smaller.

## 2026-09-30

Rename the market's `underlying_locked` and `quote_locked` to `underlying_owed`
and `quote_owed`. Each counts what the vault owes, to writers as collateral and
to writers and holders as settlement proceeds waiting to be collected, and
"locked" did not say to whom. The account layout is unchanged.

## 2026-09-10

The `Market` account is now the token authority of both vaults and signs
every transfer out of them with its own seeds. The separate dataless signer
PDA, the second bump `Market` stored for it, and the extra account
`initialize_market`, `cancel_option`, `exercise_option`, `collect_proceeds`,
`reclaim_collateral` and `collect_fees` took for it are gone.

## 2026-09-04

Initial version: a fully collateralized, physically settled options venue.
A writer posts the whole obligation (the underlying for a call, the strike
in the quote token for a put) and lists an option at a premium; a buyer pays the
premium and becomes the holder; the holder may exercise before expiry; after
expiry the writer reclaims the collateral. Eight instruction handlers
(`initialize_market`, `write_option`, `buy_option`, `cancel_option`,
`exercise_option`, `collect_proceeds`, `reclaim_collateral`,
`collect_fees`), a custody ledger on the market account asserted after every
transfer, and a LiteSVM suite covering both kinds and all three exits.
