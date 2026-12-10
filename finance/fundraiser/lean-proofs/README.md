# Fundraiser: Lean proofs

[Lean 4](https://lean-lang.org/) proofs about the fundraiser program, for **every** amount and **every** sequence of `initialize_fundraiser`, `contribute`, `check_contributions`, `refund`, `close_fundraiser` and `close_contribution` calls, across any number of fundraisers and contributors.

Lean is a proof assistant: a theorem in it is a statement plus a proof, and `lake build` has Lean's kernel check every proof. A false statement cannot be proved, so a build that passes means every theorem below holds for all inputs the theorem's hypotheses allow. The [`kani-proofs/`](../kani-proofs/) crate checks the program's accounting by model checking; the two are compared [below](#compared-with-the-kani-harnesses).

## What is proved

Each statement below is a Lean theorem, checked by `lake build`, with no `sorry` and no axioms beyond Lean's standard three (`propext`, `Classical.choice`, `Quot.sound`).

A **run** starts with no fundraisers and no contributions and is any sequence of steps, by anyone and in any order. A step is a successful call of one of the program's six instructions, or something anyone can do without the program: send tokens between wallets, send tokens straight into a fundraiser's vault, create a wallet's associated token account (ATA), close their own empty ATA, or let time pass.

**No run creates or destroys a token.** `reachable_total` in [Invariant.lean](Fundraiser/Proofs/Invariant.lean): every mint's total, over the wallets' ATAs and the fundraisers' vaults, is the same after a run as before it.

**Every fundraiser keeps its books.** `reachable_inv` in [Invariant.lean](Fundraiser/Proofs/Invariant.lean): after any run, every open fundraiser satisfies `FundraiserInv`:

- it started no later than now, so the Rust's `checked_sub` on the clock never fails;
- `open_contributions` is exactly the number of open contributions to it;
- while it is unclaimed, `current_amount` is exactly the sum of those contributions' amounts;
- while it is unclaimed, its vault holds at least `current_amount`;
- once it is claimed, `current_amount` had reached the target.

A contribution exists only while its fundraiser does. So no contribution outlives its fundraiser, and `initialize_no_contributions` shows a new fundraiser at the same maker never starts with an old contribution.

**A refund succeeds whenever it should.** `refund_succeeds_iff` in [Guarantees.lean](Fundraiser/Proofs/Guarantees.lean): on any reachable state, `refund` for a contributor succeeds exactly when the fundraiser exists, has ended (`elapsed_days >= duration`), is below its target, and the contribution and the contributor's ATA for the mint exist. None of the handler's arithmetic checks and no transfer can stop it. Anyone can create the contributor's ATA.

**A refund pays exactly the contribution.** `refund_pays`: a successful `refund` moves exactly the contribution's amount from the vault into the contributor's ATA and closes the contribution. `refund` needs no signature from the contributor: anyone can send it, and the tokens still go to the contributor. No other ATA, fundraiser or contribution changes.

**Only the maker claims, and only at the target.** `claim_requires_target`: a successful `check_contributions` was signed by the fundraiser's maker, on an unclaimed fundraiser whose `current_amount` had reached its target. It marks the fundraiser claimed and pays the whole vault into the maker's ATA. `claim_succeeds_iff`: on any reachable state, those conditions are also enough; paying the vault out can never overflow the maker's ATA.

**Contributions only inside the window.** `contribute_window`: a successful `contribute` went to an unclaimed fundraiser before `duration` days had passed. It moves exactly `amount` from the contributor's ATA into the vault, and adds `amount` to both `current_amount` and the contribution.

**A fundraiser closes only with its books settled.** `close_requires`: on any reachable state, a successful `close_fundraiser` was signed by the maker of a fundraiser with `open_contributions = 0`, so by the invariant no contribution to it exists. If it was unclaimed, it had also ended below its target with `current_amount = 0`. The whole vault, which then holds only tokens sent straight to it, goes to the maker.

**Once the target is met, only the maker's claim moves the funds.** `no_refund_after_target`: while a fundraiser's `current_amount` is at least its target, every `refund` fails. `met_target_only_claim_moves`: every step on such an unclaimed fundraiser either is the maker's own `check_contributions`, or leaves it unclaimed, at or above its target, with a vault that has not shrunk. This is a property of the design: once a raise meets its target, the maker alone decides when the tokens leave the vault. If the maker never claims, the contributed tokens stay in the vault, and no contributor can take theirs back.

## Compared with the Kani harnesses

The [`kani-proofs`](../kani-proofs/) crate checks the accounting on its own: that `open_contributions` counts the open contribution accounts and `current_amount` sums their amounts over bounded sequences of calls among three contributors, and that refunds on a failed raise sum back to `current_amount`.

The Lean proofs cover runs of any length, with any number of contributors and fundraisers, and include the token transfers: that every mint's total is conserved, that a vault always backs `current_amount`, and that `refund`, `check_contributions`, `contribute` and `close_fundraiser` succeed exactly when, or only when, the theorems above say.

## What is modelled

The proofs are about a Lean model of the Anchor v2 program in [`../anchor/`](../anchor/), written by hand from its source. They are not about the compiled program that runs onchain. If the model differs from the Rust, a theorem says nothing about the Rust where they differ, so a change to a handler in `../anchor/` needs the same change in [Model.lean](Fundraiser/Model.lean). Each handler there runs the account constraints' checks in the order of the struct's fields, then the handler body, so the two can be read side by side. The tests below check the model against the outcomes the Rust tests assert.

The model makes these choices:

- **Token accounts.** A wallet's ATA for a mint is a balance, or absent. The program only uses ATAs, so other token accounts a wallet holds are not modelled, and a mint's total counts ATAs and vaults only.
- **Fundraisers and vaults.** A fundraiser is keyed by its maker, as its PDA seeds `"fundraiser"` and the maker are. Its vault exists exactly while the fundraiser does, so the vault's balance is stored in the fundraiser. A contribution is keyed by the maker and the contributor: its seeds are `"contribution"`, the fundraiser's address and the contributor, and the maker fixes the fundraiser's address.
- **Token transfers.** A `transfer_checked` CPI is modelled by its effect on two balances: it fails if the source lacks the amount, or if the destination would pass `u64::MAX`. A failed handler changes nothing, as a failed transaction does.
- **Exact amounts.** The model assumes every transfer moves exactly the amount requested, which fails for a mint with a transfer fee.
- **Accounts.** Signers, PDA seeds and mint constraints are modelled only where they decide whether a handler runs: `check_contributions` and `close_fundraiser` need the maker's signature, the fundraiser's mint is the mint every transfer uses, and the contributor's ATA must already exist for `contribute` and `refund`. The maker's ATA in `check_contributions` and `close_fundraiser` is `init_if_needed`, so the model creates it if needed; that cannot fail, so the model does it just before the transfer. Rent and lamports are not modelled. The model assumes `initialize_fundraiser` can create the vault. With `init` it cannot if anyone created the vault first; [pull request #234](https://github.com/quicknode/solana-program-examples/pull/234) switches it to `init_if_needed`. With `init_if_needed`, a vault someone created first holding some tokens ends in the same state as an empty vault that `initialize_fundraiser` created and that was then sent those tokens, a step the model covers.
- **Mint of `check_contributions`.** Its `mint_to_raise` account has no `address = fundraiser.mint_to_raise` constraint, unlike the other handlers. The model always uses the fundraiser's mint. A maker who passes another mint, with the fundraiser's ATA for it as `vault`, marks the fundraiser claimed without emptying the real vault; `close_fundraiser`, which does check the mint, later pays that vault to the maker.
- **New contributions.** `contribute` counts a new contribution when the stored bump is 0, which holds right after `init_if_needed` creates the account. The model treats an absent contribution as new, which assumes the canonical bump it then stores is never 0.
- **Time.** The clock is a `Nat` that only moves forward, and `elapsed_days` is `(now - start) / 86400` on `Nat`. The model assumes every timestamp fits in an `i64`. `reachable_inv` shows `start <= now`, so the Rust's `checked_sub` never fails and its `i64` division gives the same result.
- **Overflow checks.** `one_major_unit = 10^decimals` must be below `2^64`, and in `initialize_fundraiser` so must `3 * 10^decimals`, or the handler fails with `MathOverflow`. `open_contributions` is a `u32`, so counting a new contribution fails with `MathOverflow` at `2^32`. The instruction arguments (`amount`, `duration`) are `Nat`s: values the Rust types cannot hold are allowed, and the theorems cover them too.
- **Closing.** `close_fundraiser` moves the whole vault to the maker's ATA, then closes the vault and the fundraiser. `refund` and `close_contribution` delete the contribution.
- **Mint supply.** A run starts with every mint's total in a `u64`, as the token program guarantees. Minting and burning are not steps of a run.
- **Finite runs.** `W` bounds the wallets a run uses, so a mint's total is a finite sum. Every theorem holds for every `W`.

## Tests

[Tests/AnchorTestScenarios.lean](Tests/AnchorTestScenarios.lean) replays every scenario in the Rust test suite on the model and checks the outcomes those tests assert, with token balances and fundraiser fields:

- `test_initialize_fundraiser`, `test_contribute_inside_window_succeeds` and `test_contributions_accumulate_in_one_contribution`: the fundraiser's fields, the vault and the contribution after each step
- `test_refund_after_deadline_target_not_met_succeeds` and `test_anyone_can_refund_a_contributor`: the contributor has their 20 tokens back, and the contribution is closed
- `test_check_contributions_success_pays_maker_and_marks_claimed`: the maker holds the 30 tokens raised and the fundraiser is claimed
- `test_close_fundraiser_after_failed_raise_allows_a_new_raise`, `test_close_fundraiser_after_claim_allows_a_new_raise`, `test_stale_contribution_cannot_refund_from_next_raise` and `test_close_fundraiser_sweeps_direct_donations_to_maker`: the fundraiser closes, a new one starts empty, and the balances the tests check
- every test that expects a failure: the same error (`InvalidAmount`, `FundraiserEnded`, `ContributionTooSmall`, `FundraiserNotEnded`, `TargetMet`, `FundraiserClaimed`, `TargetNotMet`, `FundraiserNotClaimed`, `RefundsOutstanding`, `ContributionsOpen`, the System Program's `AccountAlreadyInUse`, and the runtime's `UninitializedAccount`, which the model calls `accountNotInitialized`), and the balances those tests check afterwards

Where a test mints tokens straight into the vault, the model has a funded wallet send them there. Rent is not modelled, so the lamport checks are left out. A failing check fails the build.

## Building

Install [elan](https://github.com/leanprover/elan), then run:

```bash
lake build
```

This builds the model, the proofs and the tests. The toolchain is pinned in `lean-toolchain` (Lean 4.36.0). The project uses core Lean only, without Mathlib, so a clean build takes under a minute.

To check every declaration's axioms:

```bash
lake env lean scripts/CheckAxioms.lean
```

It fails if any declaration in the `Fundraiser` namespace depends on an axiom other than `propext`, `Classical.choice` and `Quot.sound`. A `sorry` counts as such an axiom, so a passing run also means there is no `sorry`.
