# Changelog

## 2026-12-23

- Anyone can create a market, and a pair of tokens can have many.
  `initialize_market` takes a new first argument `market_id: u64`, and the
  market's address is derived from the seeds `"market"`, the underlying
  token, the quote token, the admin's address and `market_id`
  (little-endian). Before, the address came from the two tokens only, so
  there was one market per pair, and only the program's upgrade authority
  could create it. The `Market` account stores the new `market_id` field
  after `admin`, which makes it 8 bytes longer; every instruction that
  checks the market's address or signs as the market uses the stored `admin`
  and `market_id`. `initialize_market` no longer takes the `ProgramData`
  account, and the error `NotUpgradeAuthority` (code 6012, the last one) is
  removed, so the other codes are unchanged. Addresses derived from the
  market's address (the two vaults and every option) are derived as before.
  Clients must pass `market_id`, drop the `ProgramData` account and derive
  the market's address from the new seeds; markets created by the earlier
  build are at addresses this build does not accept. The test
  `only_the_upgrade_authority_can_create_a_market` is replaced by
  `two_wallets_each_create_a_market_for_the_same_pair`,
  `a_market_cannot_be_created_at_another_wallets_address`,
  `one_wallet_creates_a_second_market_for_the_same_pair`,
  `creating_the_same_market_twice_is_refused` and
  `admin_of_one_market_cannot_collect_the_fees_of_another`.

## 2026-12-18

Ported to Quasar 0.2.0 (rev `1515a67`), built with Rust 1.99.1. The program,
its instructions and discriminators, accounts and their order, account
layouts, seeds and `declare_id` are unchanged, and it still takes Classic
Token Program tokens only.

- Instruction arguments are `#[derive(InstructionData)]` structs
  (`InitializeMarketArgs`, `WriteOptionArgs`, `BuyOptionArgs`), PDAs are
  `Pda<..>` with `seeds(..)` constraints that check the bumps the accounts
  store, and state is read with getters and written with setters.
- Mints and token accounts are `InterfaceAccount<Mint>` and
  `InterfaceAccount<TokenAccount>`, because Quasar 0.2.0's IDL build cannot
  describe the classic layout. `Program<Token>` keeps every call on the
  Classic Token Program.
- `quasar-spl` 0.2.0 has no `transfer_checked`, no way to create a token
  account at a PDA with `init`, and no Associated Token Account support, so
  `src/instructions/shared.rs` and `initialize_market.rs` build those calls
  by hand: `TransferChecked`, `InitializeAccount3`, and the Associated Token
  Account program's `CreateIdempotent`.
- `initialize_market` creates both vaults with `system::create` signed by
  their seeds, then initializes them. The 0.1.0 build declared them
  `init(idempotent)`, but no account can exist at either address before the
  call, since only this program can sign for them.
- `write_option`, `cancel_option`, `reclaim_collateral` and
  `collect_proceeds` call `CreateIdempotent` for the writer's underlying
  account at the start of the handler, every time. That program creates the
  account if needed and refuses an address that is not the writer's
  associated token account, or an existing account with another mint or
  owner. It costs a call even when the account exists.
- Framework error codes changed with Quasar 0.2.0: a failed `has_one` is
  `HasOne` (3004, was `HasOneMismatch`), one address in two account slots is
  `DuplicateAccount` (3000, was `AccountBorrowFailed`), an uncreated option
  account is `DataLength` (3002, was `IllegalOwner`), and a wrong PDA is
  `ProgramError::InvalidSeeds`. The program's own errors keep their codes
  from 6000.
- The tests moved from `src/tests.rs` to `tests/options.rs` on the 0.2.0
  `quasar-test` harness, which loads the Associated Token Account program
  from `mollusk-svm-programs-token`. All 35 (the 34 of the 0.1.0 suite and
  `only_the_upgrade_authority_can_create_a_market`) keep their scenarios and
  assertions; the four that check framework errors assert the new codes.
- `NotUpgradeAuthority` keeps code 6012, but Quasar 0.2.0's `#[error_code]`
  numbers errors by position and refuses an explicit code such as the
  0.1.0 build's `NotUpgradeAuthority = 6012`. `OptionsError` therefore gains
  `TransferFeeNotSupported` at 6011, the Anchor versions' code for it, to
  hold the place. This build never returns it: it takes Classic Token
  Program tokens only, which cannot carry a transfer fee.

## 2026-12-22

- Only the program's upgrade authority can create a market (new error `NotUpgradeAuthority`, code 6012, the same code as in the Anchor versions; the other codes are unchanged). `initialize_market` could be called by anyone, and there is one market per pair of tokens, so the first caller chose the admin and the fee for the pair for good. `initialize_market` now takes the program's `ProgramData` account, placed after `quote_vault` and before `token_program`, and fails unless `admin` is the upgrade authority stored there. Clients must pass the new account. Tested by `only_the_upgrade_authority_can_create_a_market`.

## Unreleased, 2026-10-07

`buy_option` takes the five terms the buyer read from the option (`kind`,
`underlying_amount`, `strike_amount`, `premium` and `expiry`) and refuses
the purchase with the new error `OptionTermsChanged` unless the option still
has exactly those terms. Without it a writer could cancel an option and
write a new one at the same address (the same `id`) at a higher premium, on
fewer shares or with a sooner expiry while a purchase was on its way, the
switched-offer attack the escrow's `take_offer` already refuses. New tests
`buy_option_refuses_a_switched_option` (four switches, each refused with
nothing moved) and `buy_option_succeeds_when_the_terms_match`. The suite's
`buy_option` helper passes the option's current terms, and
`buy_option_with_terms` passes the terms a buyer saw earlier.

`write_option`, `cancel_option`, `reclaim_collateral` and `collect_proceeds`
take the writer's underlying account as their associated token account and
create it with `init(idempotent)` if it does not exist, at the writer's
expense, so a put writer who has never held the underlying can write,
cancel, reclaim and collect. Each takes the associated token program, and
the three that did not already take the system program now do. The suite's
NVDAx accounts are now each character's associated token account. New tests
`put_writer_without_an_underlying_account_writes_and_reclaims` and
`put_writer_without_an_underlying_account_writes_and_cancels` start Carol
with no NVDAx account (`setup_with_carol_holding_no_nvdax_account`) and pin
her rent and token balances to the minor unit.

The `Market` doc comment names the `*_owed` counters instead of the old
`*_locked` names.

## Unreleased, 2026-10-05

The venue's fee rounds up: `split_premium` takes the ceiling of
`premium * fee_bps / 10_000` and pays the writer the premium minus the fee,
so the venue, not the writer, takes the rounding minor unit on a premium that
is not a multiple of the rate. The walkthrough's premiums (25 and 20 USDC at
1%) are multiples of the rate, so their fees (0.25 and 0.20 USDC) are the
same either way. New test `fee_rounds_up_and_the_writer_takes_the_remainder`
buys a 10.000001 USDC option and checks a fee of 0.100001 USDC and 9.90 USDC
to the writer. The Kani harness `proof_premium_split_conserves_the_premium`
checks the exact ceiling, and its unit tests the rounded cases, including a
one-minor-unit premium that rounds entirely into the fee at the highest rate.
NVDAx is minted with 8 decimals in the suite, as the real token is, and USDC
with 6: 5 NVDAx is 500,000,000 minor units; every USDC amount is unchanged.

## Unreleased, 2026-10-04

The quasar-test suite asserts the error code of every refusal (`fails_with`
for the program's and Quasar's own errors, `fails` for the runtime's) instead
of only that the transaction failed. New test
`reclaim_collateral_after_expiry_returns_the_strike_to_the_put_writer`
follows the put from purchase to expiry and reclaim.
`writer_cannot_buy_their_own_option` asserts `AccountBorrowFailed`, the
refusal Quasar's account parsing gives the duplicate `buyer` and `writer`
slots. The purchase tests count the token program invocations in the logs, so
they show the token transfers a buy makes: two with a fee, one without. The
Kani crate gains `proof_collect_fees_pays_only_the_fees_owed`.

## 2026-10-03

The option now stores `underlying_amount` and `strike_amount`, the two amounts
that change hands, instead of `contracts`, `underlying_per_contract` and
`strike_per_contract`, which the program only ever multiplied together.
`write_option` takes the two amounts as arguments in place of the three
quantities. Settlement does no arithmetic: the collateral is one stored amount
and the exercise payment is the other. The write-time overflow check, and the
test that wrote an option whose collateral overflowed, are gone. The account
layout changes.

## 2026-09-30

Rename the market's `underlying_locked` and `quote_locked` to `underlying_owed`
and `quote_owed`. Each counts what the vault owes, to writers as collateral and
to writers and holders as settlement proceeds waiting to be collected, and
"locked" did not say to whom. The Quasar helpers `add_locked` and `sub_locked` are now `add_owed` and
`sub_owed`. The account layout is unchanged.

## 2026-09-10

The `Market` account is now the token authority of both vaults and signs
every transfer out of them with its own seeds. The separate dataless signer
PDA, the second bump `Market` stored for it, and the extra account
`initialize_market`, `cancel_option`, `exercise_option`, `collect_proceeds`,
`reclaim_collateral` and `collect_fees` took for it are gone.

## 2026-09-04

Initial version: Quasar port of the options example, matching the Anchor
sibling's design and math. `kind` and `status` are `u8` constants, the
writer's premium account is bound by owner and mint in `buy_option`, and
every token account must exist before it is used.
