# Escrow: Lean proofs

[Lean 4](https://lean-lang.org/) proofs about the escrow program, for **every** amount and **every** sequence of `make_offer`, `take_offer` and `cancel_offer` calls, across any number of offers.

Lean is a proof assistant: a theorem in it is a statement plus a proof, and `lake build` has Lean's kernel check every proof. A false statement cannot be proved, so a build that passes means every theorem below holds for all inputs the theorem's hypotheses allow. The [`kani-proofs/`](../kani-proofs/) crate checks each handler's arithmetic by model checking; the two are compared [below](#compared-with-the-kani-harnesses).

## What is proved

Each statement below is a Lean theorem, checked by `lake build`, with no `sorry` and no axioms beyond Lean's standard three (`propext`, `Classical.choice`, `Quot.sound`).

A **run** starts with no open offers and is any sequence of steps, by anyone and in any order. A step is a successful `make_offer`, `take_offer` or `cancel_offer` call, or something anyone can do without the program: send tokens between wallets, send tokens straight into an offer's vault, create a wallet's associated token account (ATA), or close their own empty ATA.

**No run creates or destroys a token.** `reachable_total` in [Invariant.lean](Escrow/Proofs/Invariant.lean): every mint's total, over the wallets' ATAs and the offers' vaults, is the same after a run as before it.

**Every open offer stays backed.** `reachable_inv` in [Invariant.lean](Escrow/Proofs/Invariant.lean): after any run, every open offer trades two different mints, wants some token B, and has a vault holding at least the non-zero amount its maker deposited. A vault only grows until its offer closes, and `offer_closed_by` shows that only a `take_offer` or the maker's own `cancel_offer` closes it.

**A successful take keeps the terms the taker signed for.** `take_terms` in [Guarantees.lean](Escrow/Proofs/Guarantees.lean): a `take_offer` that succeeds pays the taker the whole vault, which is at least `minimum_token_a_out` and at least what the maker deposited, for exactly the token B the offer wants, which is at most `maximum_token_b_in`, and that token B reaches the maker. This holds whatever happened to the offer before the take landed, so the bait and switch the tests try (cancel the offer and re-make the same id at worse terms) can only make the take fail.

**When a take succeeds.** `take_succeeds_iff`: on any reachable state, `take_offer` on an open offer succeeds exactly when the taker is not the maker, the terms still hold, both wallets' token-B ATAs exist and the taker holds the token B the offer wants. No transfer into an ATA can overflow: a mint's total is a `u64`, and the two accounts a transfer joins hold part of it.

**No one can lock a maker's tokens.** `cancel_succeeds_iff`: on any reachable state, the maker's `cancel_offer` succeeds exactly when their token-A ATA exists, which anyone can create. `cancel_returns` shows it puts the whole vault, at least what the maker deposited, back in that ATA.

## Compared with the Kani harnesses

The [`kani-proofs`](../kani-proofs/) crate checks each handler's token arithmetic on its own: a transfer conserves its two accounts, a take pays the maker the price and honours the taker's bounds, a cancel returns the vault, the offer-id seed encoding round-trips. It also checks lamport conservation when the offer account closes, which the Lean model does not cover.

The Lean proofs are about whole runs instead of one call: that the totals hold across any sequence of calls on many offers at once, that every open offer stays backed, which calls can close an offer, and that `take_offer` and `cancel_offer` succeed exactly when the theorems above say.

## What the model covers, and what it does not

The proofs are about a Lean model of the Anchor v2 program in [`../anchor/`](../anchor/), written by hand from its source. They are not about the compiled program that runs onchain. If the model differs from the Rust, a theorem says nothing about the Rust where they differ, so a change to a handler in `../anchor/` needs the same change in [Model.lean](Escrow/Model.lean). Each handler there runs the account constraints' checks in the order of the struct's fields, then the handler body, so the two can be read side by side. The tests below check the model against the outcomes the Rust tests assert.

The model makes these choices:

- **Token accounts.** A wallet's ATA for a mint is a balance, or absent. The program only uses ATAs, so other token accounts a wallet holds are not modelled, and a mint's total counts ATAs and vaults only.
- **Token transfers.** A `transfer_checked` CPI is modelled by its effect on two balances: it fails if the source lacks the amount, or if the destination would pass `u64::MAX`. A failed handler changes nothing, as a failed transaction does.
- **Exact amounts.** The model assumes every transfer moves exactly the amount requested, which fails for a mint with a transfer fee.
- **Accounts.** Signers, PDA seeds and mint constraints are modelled only where they decide whether a handler runs: an offer is keyed by its maker and id, `cancel_offer` needs the maker's signature, and one wallet cannot fill both sides of a trade. Rent and lamports are not modelled. The model assumes `make_offer` can create the vault. With `init` it cannot if anyone created the vault first; [pull request #234](https://github.com/quicknode/solana-program-examples/pull/234) switches it to `init_if_needed`. With `init_if_needed`, a vault someone created first holding some tokens ends in the same state as an empty vault that `make_offer` created and that was then sent those tokens, a step the model covers.
- **Mint supply.** A run starts with every mint's total in a `u64`, as the token program guarantees. Minting and burning are not steps of a run.
- **Finite runs.** `W` and `I` bound the wallets and offer ids a run uses, so a mint's total is a finite sum. Every theorem holds for every `W` and `I`.

## Tests

[Tests/AnchorTestScenarios.lean](Tests/AnchorTestScenarios.lean) replays scenarios from the Rust test suite on the model and checks the outcomes those tests assert:

- `test_take_offer`: Bob ends with 1,250 USDC and no TSLAx, Alice with 750 USDC and 1 TSLAx
- `test_cancel_offer`: Alice has her 1,000 USDC back
- `test_cancel_offer_rejects_non_maker`, the zero-amount tests and `test_make_offer_rejects_same_mint`: the errors they expect
- both switched-offer tests: Bob's take fails with `OfferTermsChanged` and moves nothing

A failing check fails the build.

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

It fails if any declaration in the `Escrow` namespace depends on an axiom other than `propext`, `Classical.choice` and `Quot.sound`. A `sorry` counts as such an axiom, so a passing run also means there is no `sorry`. The `lean.yml` workflow runs both commands on every push and pull request.
