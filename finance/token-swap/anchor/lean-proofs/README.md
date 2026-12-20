# Token-swap (AMM): Lean proofs

[Lean 4](https://lean-lang.org/) proofs about the token swap's arithmetic and handlers, for **every** `u64` amount rather than a bounded range.

Lean is a proof assistant: a theorem in it is a statement plus a proof, and `lake build` has Lean's kernel check every proof. A false statement cannot be proved, so a build that passes means every theorem below holds for all inputs the theorem's hypotheses allow. The [`kani-proofs/`](../../kani-proofs/) crate checks much of the same arithmetic by model checking, over bounded inputs; the two are compared [below](#compared-with-the-kani-harnesses).

## What is proved

Each statement below is a Lean theorem, checked by `lake build`, with no `sorry` and no axioms beyond Lean's standard three (`propext`, `Classical.choice`, `Quot.sound`).

**Every pool a sequence of instructions can reach is valid.** `reachable_inv` in [Invariant.lean](TokenSwap/Proofs/Invariant.lean): after `initialize_pool` and any sequence of successful `deposit_liquidity`, `withdraw_liquidity`, `swap_tokens` and `claim_admin_fees` calls, by anyone and in any order, with any tokens anyone sends straight into a reserve in between (`transferIn`), the pool satisfies `Pool.Inv`:

- both vault balances fit in `u64`
- the admin is owed no more than each vault holds
- both effective reserves (vault balance minus what the admin is owed) are non-zero

Each handler's own step is a separate theorem: `initializePool_inv`, `depositLiquidity_inv`, `withdrawLiquidity_inv`, `swapTokens_inv` and `claimAdminFees_inv`.

**Three of `swap_tokens`' checks can never fail.** `swapTokens_eq_spec` in [Swap.lean](TokenSwap/Proofs/Swap.lean): on a valid pool with a valid config, a swap whose input fits in the input vault does exactly what `swapSpec` does. `swapSpec` is `swap_tokens` with the checked arithmetic, the `EmptyPoolReserve` check and the onchain `k` check removed. So on every reachable pool such a swap can fail only with `InsufficientBalance`, `SlippageExceeded` or a token-program error (`reachable_swap_failures`). It never fails with `MathOverflow`, `EmptyPoolReserve` or `InvariantViolated`.

**A swap never decreases `k`.** `constantProduct_k_with_fee`: with `t` taxed input going into reserve `r` and `floor(t·o / (r+t))` coming out of reserve `o`, `r·o ≤ (r + t + keep)·(o − out)`, where `keep` is the part of the fee left in the pool. `constantProductOut_lt` shows that a swap into a non-empty pool never pays out the whole other reserve.

**Depositing and then withdrawing never profits.** `deposit_then_withdraw_no_profit` in [RoundTrip.lean](TokenSwap/Proofs/RoundTrip.lean): a wallet that calls `deposit_liquidity` on a valid pool and then `withdraw_liquidity` with exactly the LP tokens that deposit minted ends with no more of either token than it started with.

**The fee split is exact.** `feeSplit_eq` in [Fees.lean](TokenSwap/Proofs/Fees.lean): for a valid config and any `u64` input, the fee arithmetic never fails. It returns the fee rounded up, the admin's slice of the fee rounded up, and `input − fee`. `tradingFee_le` and `adminPortion_le` show the fee is at most the input and the admin's slice is at most the fee.

**`integer_sqrt` is the exact floor square root.** `integerSqrt_spec` in [Sqrt.lean](TokenSwap/Proofs/Sqrt.lean): for every `n`, the result `s` satisfies `s² ≤ n < (s+1)²`. This covers Newton's loop and its termination.

**Liquidity arithmetic.** These are in [Liquidity.lean](TokenSwap/Proofs/Liquidity.lean):

- `withdrawShare_lt`: burning at most the LP supply pays out strictly less than the reserve, because the 100 never-minted `MINIMUM_LIQUIDITY` units keep a share
- `mint_eq_zero_iff`: a deposit mints zero LP tokens exactly when the reserve exceeds `amount · (lp_supply + 100)`, a case `deposit_liquidity` refuses with `DepositTooSmall`
- `clampA_le`: the pool-ratio clamp never takes more of either token than the caller offered

## Compared with the Kani harnesses

The [`kani-proofs`](../../kani-proofs/) crate model-checks the same arithmetic, with each harness's inputs bounded so the SAT solver finishes:

- the fee split, for inputs up to 4095
- `k` never decreasing, for reserves and input up to 63
- the floor square root, for `n` up to 255
- withdraw never exceeding the reserve, for values up to 4095
- the deposit/withdraw round trip, for values up to 31
- the deposit clamp, for values up to 31

Here the matching statements hold for every value. The Lean proofs also prove things the harnesses do not state:

- the pool invariant across any sequence of instructions
- which of `swap_tokens`' error paths are unreachable
- the round trip as a statement about the two handlers, not only their formulas

The Kani crate also checks two bounds the Lean proofs do not state. One is a lower bound on the round trip (it loses less than one minor unit plus one LP token's worth). The other is the cost of a donation attack in terms of the attacker's LP holding.

## What the model covers, and what it does not

The proofs are about a Lean model of the Anchor v2 program in the parent directory, [`../`](../), written by hand from its source. They are not about the compiled program that runs onchain. If the model differs from the Rust, a theorem says nothing about the Rust where they differ, so a change to a handler in `../programs/` needs the same change in [Program.lean](TokenSwap/Program.lean). [Program.lean](TokenSwap/Program.lean) follows each handler statement by statement, in the order the Rust runs them, so the two can be read side by side. The tests below check the model against the numbers the Rust tests assert.

The model makes these choices:

- **Checked arithmetic.** `checked_mul`, `checked_add`, `checked_sub`, `checked_div` and `try_from` on `u64` and `u128` are modelled as operations that return `MathOverflow` outside the type's range ([Rust.lean](TokenSwap/Rust.lean)).
- **Token transfers.** A `transfer_checked` or `mint_to` CPI is modelled by its effect on two balances: it fails if the source lacks the amount, or if the destination would pass `u64::MAX`. Burning works the same way. A failed handler changes nothing, as a failed transaction does.
- **Transfers into the reserves.** Anyone can send tokens straight to `pool_a` or `pool_b` with an ordinary token transfer, outside this program. `transferIn` models that, and it is one of the steps `reachable_inv` covers. Anyone can also create a reserve, with tokens in it, before its pool opens. `initialize_pool` prices the creator's LP tokens from their deposit alone, so a pool opened on such a reserve ends in the same state as one opened on an empty reserve and then sent those tokens, which `reachable_inv` already covers.
- **Exact amounts.** The model assumes every transfer moves exactly the amount requested. That would fail for a token with a transfer fee, where the reserve receives less than the amount sent. `initialize_pool` refuses a token with the Token Extensions transfer fee extension (`TransferFeeNotSupported`), so the assumption holds for every token a pool can hold. The refusal is checked by the Rust test `test_initialize_pool_refuses_a_token_with_a_transfer_fee`, not by the model.
- **Accounts.** Account validation is not modelled: signers, PDA seeds, mint and owner constraints. Each handler takes the balances of accounts the Anchor constraints have already matched.
- **Config.** `Config.Valid` is the constraint `initialize_config` enforces: the fee and the admin share are both below 10,000 basis points.

## Tests

[Tests/AnchorTestScenarios.lean](Tests/AnchorTestScenarios.lean) replays scenarios from the Rust test suite on the model and checks the values those tests assert:

- the front-running test: 44,444,444 ACME taken from the attacker, and 66,666,666 LP tokens minted
- the admin-fee test: claims of 8,335 and then 4,168
- the minimum-liquidity cases
- `integer_sqrt` at the top of `u128`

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

It fails if any declaration in the `TokenSwap` namespace depends on an axiom other than `propext`, `Classical.choice` and `Quot.sound`. A `sorry` counts as such an axiom, so a passing run also means there is no `sorry`. The `lean.yml` workflow runs both commands on every push and pull request.
