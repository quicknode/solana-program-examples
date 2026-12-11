# Lending: Lean proofs

[Lean 4](https://lean-lang.org/) proofs about the lending program, for **every** amount, price and **every** sequence of its sixteen instructions, by anyone, across any number of markets, reserves, obligations and wallets.

Lean is a proof assistant: a theorem in it is a statement plus a proof, and `lake build` has Lean's kernel check every proof. A false statement cannot be proved, so a build that passes means every theorem below holds for all inputs the theorem's hypotheses allow. The [`kani-proofs/`](../kani-proofs/) crate checks the program's arithmetic by model checking; the two are compared [below](#compared-with-the-kani-harnesses).

## What is proved

Each statement below is a Lean theorem, checked by `lake build`, with no `sorry` and no axioms beyond Lean's standard three (`propext`, `Classical.choice`, `Quot.sound`).

A **run** starts from a state satisfying `Init` (no reserves, no obligations, no collateral vaults, no share tokens) and is any sequence of steps (`Step`, `Reachable` in [Model.lean](Lending/Model.lean)), by anyone and in any order. A step is a successful call of one of the program's instructions (`initialize_lending_market`, `initialize_reserve`, `update_reserve_config`, `set_price`, `collect_program_fees`, `refresh_reserve`, `deposit_reserve_liquidity`, `redeem_reserve_collateral`, `initialize_obligation`, `refresh_obligation`, `close_obligation`, `deposit_obligation_collateral`, `withdraw_obligation_collateral`, `borrow_obligation_liquidity`, `repay_obligation_liquidity`, `liquidate_obligation`), or something anyone can do without the program: send tokens between wallets (`transfer`), send tokens straight into a reserve's liquidity vault (`donateReserve`) or an obligation's collateral vault (`donateShareVault`), create a wallet's token account (`createAta`), close their own empty one (`closeAta`), or let time pass (`tick`).

In a run the oracle is arbitrary. Every step that reads a price (`borrow`, `withdraw`, `liquidate`) takes any outcome of the price checks, a price or an error, and a `refresh_obligation` step may write any cached values (`Valuation`) at all: the theorems about runs hold whatever the oracle says and whatever an obligation's cached health is. `refreshObligation_step` in [Handlers.lean](Lending/Proofs/Handlers.lean) shows the real `refresh_obligation` is one of those steps. Amounts that depend on prices still pass every check the Rust makes before tokens move.

### Across every run

**No run creates or destroys a token.** `reachable_total` in [Conservation.lean](Lending/Proofs/Conservation.lean): every liquidity token's total, over the wallets' token accounts and the reserves' liquidity vaults, is the same after a run as before it. `step_total` shows the per step form: each token's total moves exactly as its minted count (`minted`) does.

**Share tokens match the share supply.** `reachable_shares`: after any run, the share tokens of a reserve held in wallets' accounts, in obligations' collateral vaults, and in any liquidity vault, add up to exactly that reserve's `share_mint_supply`.

**Every reserve and obligation keeps its books.** `reachable_inv` in [Step.lean](Lending/Proofs/Step.lean): after any run the state satisfies `Inv` ([Invariant.lean](Lending/Proofs/Invariant.lean)). Every reserve satisfies `ReserveInv`: its config passes `ReserveConfig::validate`, its accumulation factor is at least `FIXED_POINT_SCALE`, its liquidity vault holds at least `available_liquidity`, and `accumulated_program_fees` is at most its gross liquidity. Every obligation satisfies `ObligationInv`: no reserve appears twice among its deposits or its borrows, and each deposit entry is backed by its collateral vault. A collateral vault exists only for a deposit entry of an existing obligation.

The parts of `Inv` one at a time, in [Safety.lean](Lending/Proofs/Safety.lean):

- `reachable_vault_backed`: a reserve's liquidity vault holds at least `available_liquidity`.
- `reachable_fees_le`: `accumulated_program_fees` is at most `available_liquidity` plus the current borrowed amount (`debtOf`, the principal times the factor, rounded up), so `total_liquidity` never fails.
- `reachable_factor_ge`: `borrow_accumulation_factor` is at least `FIXED_POINT_SCALE`.
- `reachable_collateral_backed`: an obligation's `deposited_shares` for a reserve sit in its collateral vault for that reserve.

**Interest only grows.** `reachable_factor_mono`: once a reserve exists, every later state of the run still has it, with an accumulation factor at least as large. `accrueInterest_debt_mono`: accrual never lowers the current borrowed amount.

**The program's fee never exceeds the interest.** `accrueInterest_fee_le`: what one accrual adds to `accumulated_program_fees` is at most what it adds to the current borrowed amount, for any config `validate` accepts.

**Collecting fees pays out only fees.** `collectProgramFees_pays`: `collect_program_fees` pays out an amount at most `accumulated_program_fees` and at most `available_liquidity`. Both drop by exactly that amount, as does the vault, and the destination's balance rises by it. The share supply, the borrowed principal and the factor do not change.

### Each instruction, with the real formulas

These are in [Guarantees.lean](Lending/Proofs/Guarantees.lean).

**A deposit never mints more than it is worth.** `depositShares_value`: the shares a deposit of `amount` mints satisfy `shares * total_liquidity <= amount * total_shares`, so at the reserve's rate they are worth at most `amount`. The first deposit into an empty reserve mints `amount - MINIMUM_SHARES`.

**Depositing then redeeming never gains.** `deposit_then_redeem`: if `deposit_reserve_liquidity` of `amount` is followed by `redeem_reserve_collateral` of every share it minted, the redemption pays at most `amount`. `redeem_after_deposit_le` states the same for the reserve's numbers alone.

**A borrow stays within the limit.** `borrow_within_limit`: a borrow succeeds only on an obligation refreshed this slot and a reserve refreshed this slot, when the cached `borrowed_value` plus the borrow's value, rounded up as `market_value` rounds it, is at most `allowed_borrow_value`, and when `amount` is at most `available_liquidity`. It pays exactly `amount`, and both the obligation's entry and the reserve's total debt grow by at least `amount`.

**A withdrawal leaves the obligation within its limit.** `withdraw_within_limit`: a withdrawal takes at most the shares deposited, and while the obligation has any borrow, it succeeds only on an obligation and reserve refreshed this slot, when `borrowed_value` is at most `allowed_borrow_value` less `removedOf` the withdrawn shares (a `saturating_sub`, with every step of `removedOf` rounded up). `allowedOf_split` shows that covers what the shares backed: the allowance a refresh gives `d` shares (`allowedOf`, every step rounded down) is at most the allowance of the `d - a` left plus `removedOf` the `a` withdrawn. So a refresh right after the withdrawal, at the same prices and reserve state, still finds the borrowed value within the allowance.

**A liquidation is bounded.** `liquidate_bounds`: a liquidation succeeds only on an obligation refreshed this slot with `borrowed_value > unhealthy_borrow_value`. It repays `min(amount, debt * close_factor_bps / 10000)`, rounded down, so never more than the close factor of the borrow's debt. The shares it takes off the obligation's entry are worth at most the repayment plus the liquidation bonus, with no rounding slack, because every rounding step goes against the liquidator:

`seized * max(T, 1) * cp * 10^dr * 10000 <= repaid * rp * (10000 + bonus) * TS * 10^dc`

where `T` and `TS` are the collateral reserve's `total_liquidity` and `total_shares`, `rp` and `cp` the repay and collateral prices, and `dr` and `dc` the two reserves' decimals. `seizeShares_le` proves it for `seizeShares` alone.

**A repayment is bounded.** `repay_bounds`: a repayment pays `min(amount, debt)`, where `debt` is the borrow's current debt, so an overpayment is capped at the debt. The debt it removes, from the obligation's entry and from the reserve, is at most what it pays. Paying at least the whole debt removes the entry.

**The rate curve stays in range.** `utilizationBps_le`: `utilization_bps` is at most 10000. `aprBps_bounds`: for a config `validate` accepts and a utilization of at most 10000 bps, the annual rate is between `min_borrow_rate_bps` and `max_borrow_rate_bps`.

## Compared with the Kani harnesses

The [`kani-proofs`](../kani-proofs/) crate checks the program's formulas on bounded inputs: the rounding helpers, the accumulation factor, the fee, utilization, the rate curve, a deposit and redeem round trip, and the liquidation repay and bonus. Several harnesses shrink a constant (`FIXED_POINT_SCALE`, the 10000 bps scale) to keep the solver fast.

The Lean proofs cover every input, at the real constants, and runs of any length with any number of reserves, obligations and wallets. They also include what the formulas alone do not: the token transfers and the state they touch, conservation of every token, the vault backing `available_liquidity`, collateral backed by its vault, the factor never falling over a run, and the checks each handler makes before it moves tokens.

## What is modelled

The proofs are about a Lean model of the Anchor v2 program in [`../anchor/`](../anchor/), written by hand from its source. They are not about the compiled program that runs onchain. If the model differs from the Rust, a theorem says nothing about the Rust where they differ, so a change to a handler in `../anchor/` needs the same change in [Model.lean](Lending/Model.lean). Each handler there runs the account constraints' checks in the order of the struct's fields, then the handler body, with the same rounding and the same `u64` and `u128` overflow checks, so the two can be read side by side. The tests below check the model against the outcomes the Rust tests assert.

The model makes these choices:

- **Oracle and health in runs.** In a run, the price each handler reads is an arbitrary outcome, and a `refresh_obligation` step writes arbitrary cached values. So the theorems about runs do not rely on the oracle or on the cached health being right. `State.priceOf` computes the price as `PriceFeed::price_scaled` does, and the tests use it.
- **Token accounts.** A wallet's token account for a token is a balance, or absent. The program accepts any token account on the user's side of a transfer; the model has one per wallet and token. A token is a liquidity token or a reserve's share token. A liquidity vault exists exactly while its reserve does and reserves are never closed, so its balance is stored in the reserve (`Reserve.vault`). A reserve's liquidity token may be anything that exists, including another reserve's share token, and the token totals count it in the liquidity vault too.
- **Accounts and addresses.** Reserves, obligations and wallets are numbered. The model does not derive PDA addresses, so it does not enforce that a market has one reserve per mint or one obligation per owner; it allows more states than the Rust, and the theorems hold for all of them. Price feeds are keyed by market and mint, as their seeds are. Signers and `address` constraints are modelled where a handler checks them: the market owner for the admin instructions, the obligation owner for collateral and borrow, nobody in particular for repay and liquidate. Rent and lamports are not modelled.
- **Token transfers.** A transfer or burn fails if the source lacks the amount or does not exist, and a transfer or mint fails if the destination does not exist or would pass `u64::MAX`. A failed handler changes nothing, as a failed transaction does. The model assumes every transfer moves exactly the amount requested, which fails for a mint with a transfer fee.
- **Collateral vaults.** `deposit_obligation_collateral` creates the vault if it is missing (`init_if_needed`). A withdrawal or liquidation that empties a deposit entry sends the whole vault, including any shares sent straight to it, and closes the vault.
- **Refresh.** `refresh_obligation` reads its deposit and borrow reserves in order. The checks on the `remaining_accounts` list (count and addresses) are not modelled: the model reads each entry's reserve directly. Each entry's `market_value` is not stored, as no handler reads it.
- **Time.** Slots are a `Nat` that only moves forward. The timestamp is a `Nat` that may move either way; accrual charges nothing when it has not moved past `last_accrual_timestamp`, as in the Rust.
- **Prices.** A price feed's `exponent` is an `Int` with no `i32` bound, and `price_mantissa` an `Int`. The cluster restart slot is `State.lastRestartSlot`.
- **Mint supply.** Minting liquidity tokens and burning them outside the program are not steps of a run. The tests mint with a helper (`fund`) that is not a step.
- **Finite runs.** `W` bounds the wallets, reserves and obligations a run uses, so a token's total is a finite sum. Every theorem holds for every `W`.

## Tests

[Tests/AnchorTestScenarios.lean](Tests/AnchorTestScenarios.lean) replays the main scenarios of every Rust test file on the model and checks, with `#guard`, the outcomes those tests assert: success or the exact error, and the balances and fields they check.

- `test_deposit_redeem`: the first deposit mints `amount - MINIMUM_SHARES`, a first deposit of `MINIMUM_SHARES` fails with `DepositTooSmall`, a donation to the vault leaves the next deposit at one share per unit, redemption returns the liquidity, and a sole supplier leaves the minimum behind
- `test_rounding`: a dust deposit after interest fails with `DepositTooSmall`, 50 deposit and redeem round trips never return more than was put in, and a withdrawal lands exactly on the limit while one more unit fails with `WithdrawTooLarge`
- `test_borrow_repay`: borrowing up to 75% then one more unit (`BorrowTooLarge`), a skipped refresh (`ObligationStale`), a stale price (`StalePriceFeed`), confidence bands over and at the limit (`OracleConfidenceTooWide`), partial and capped repayment, and withdrawals with and without debt
- `test_liquidation`: a healthy obligation (`ObligationHealthy`), the close factor cap with the 459,375,000 shares seized, an over-seizing liquidation (`LiquidationTooLarge`) and a smaller one, seizing everything including donated shares, and a liquidator who is the owner
- `test_close_obligation`: closing an empty obligation, refusals with collateral or debt (`ObligationNotEmpty`) or from a stranger (`ConstraintAddress`), and the vault after partial and full withdrawals and a donation
- `test_reserve`: a new reserve's fields, and config updates refused with `InvalidConfig`, `BorrowRateAboveCeiling`, `RiskLimitLowered` and `LiquidationBonusUnpayable` or accepted, and a timestamp behind the last accrual charging nothing
- `test_interest`: the factor rises over a tenth of a year, redeemed shares return more than they cost, the fee is a tenth of the interest rounded up, and the owner collects it
- `test_security`: posting collateral from another market's reserve (`MarketMismatch`) and a stranger writing a price (`ConstraintAddress`)

Where a test mints tokens straight into a vault, the model has a funded wallet send them there. Rent is not modelled, so the lamport checks are left out. A failing check fails the build.

## Building

Install [elan](https://github.com/leanprover/elan), then run:

```bash
lake build
```

This builds the model, the proofs and the tests. The toolchain is pinned in `lean-toolchain` (Lean 4.36.0). The project uses core Lean only, without Mathlib.

To check every declaration's axioms:

```bash
lake env lean scripts/CheckAxioms.lean
```

It fails if any declaration in the `Lending` namespace depends on an axiom other than `propext`, `Classical.choice` and `Quot.sound`. A `sorry` counts as such an axiom, so a passing run also means there is no `sorry`.
