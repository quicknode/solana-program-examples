import TokenSwap.Math

/-!
# The five handlers

Mirrors `instructions/` of the Anchor program: `initialize_pool`, `deposit_liquidity`,
`withdraw_liquidity`, `swap_tokens` and `claim_admin_fees`, statement by statement, in the
order the Rust runs them. Account checks (signers, PDAs, mints, owners) are not modelled: each
handler takes the balances of accounts the Anchor constraints already matched.

A token-program CPI is modelled by its effect on balances (`debit`, `credit`). A handler that
returns `.error` changes nothing, as a failed transaction does.
-/

namespace TokenSwap

/-- `Config`: the trading fee and the admin's share of it, both in basis points. -/
structure Config where
  fee : Nat
  adminShareBps : Nat

/-- The constraints `initialize_config` puts on a `Config`. -/
def Config.Valid (config : Config) : Prop := config.fee < BPS ∧ config.adminShareBps < BPS

/-- One pool: its two reserve token accounts (`pool_a`, `pool_b`), the admin's accrued claims
on them (`admin_fees_owed_a`, `admin_fees_owed_b`) and the LP mint's supply. -/
structure Pool where
  vaultA : Nat
  vaultB : Nat
  owedA : Nat
  owedB : Nat
  lpSupply : Nat
  deriving DecidableEq, Repr

/-- The token accounts of whoever calls a handler: their token A, token B and LP tokens. -/
structure Wallet where
  a : Nat
  b : Nat
  lp : Nat
  deriving DecidableEq, Repr

/-- The reserves the LP math uses: vault balance minus what the admin is owed. -/
def Pool.effectiveA (pool : Pool) : Nat := pool.vaultA - pool.owedA
def Pool.effectiveB (pool : Pool) : Nat := pool.vaultB - pool.owedB

/-- `liquidity::deposit_and_mint_lp_tokens`: two transfers in, then the LP mint. -/
def depositAndMint (pool : Pool) (wallet : Wallet) (amountA amountB lpAmount : Nat) :
    Result (Pool × Wallet) := do
  let walletA ← debit wallet.a amountA
  let vaultA ← credit pool.vaultA amountA
  let walletB ← debit wallet.b amountB
  let vaultB ← credit pool.vaultB amountB
  let lpSupply ← credit pool.lpSupply lpAmount
  let walletLp ← credit wallet.lp lpAmount
  pure ({ pool with vaultA, vaultB, lpSupply }, { a := walletA, b := walletB, lp := walletLp })

/-- `initialize_pool`: opens a pool with its creator's deposit. -/
def initializePool (creator : Wallet) (amountA amountB : Nat) : Result (Pool × Wallet) := do
  require (amountA > 0 ∧ amountB > 0) .emptyInitialDeposit
  if amountA > creator.a ∨ amountB > creator.b then throw .insufficientBalance
  let lpAmount ← initialLpAmount amountA amountB
  depositAndMint ⟨0, 0, 0, 0, 0⟩ creator amountA amountB lpAmount

/-- `deposit_liquidity`: clamps the offered amounts to the pool's ratio and mints LP tokens. -/
def depositLiquidity (pool : Pool) (depositor : Wallet) (amountA amountB minimumLpOut : Nat) :
    Result (Pool × Wallet) := do
  if amountA > depositor.a ∨ amountB > depositor.b then throw .insufficientBalance
  let effectiveA ← sub64 pool.vaultA pool.owedA
  let effectiveB ← sub64 pool.vaultB pool.owedB
  require (effectiveA > 0 ∧ effectiveB > 0) .emptyPoolReserve
  let bRequired ← checkedDiv (← mul128 amountA effectiveB) effectiveA
  let (useA, useB) ← if bRequired ≤ amountB then do
      let bRequired ← toU64 bRequired
      pure (amountA, bRequired)
    else do
      let aRequired ← checkedDiv (← mul128 amountB effectiveA) effectiveB
      let aRequired ← toU64 aRequired
      pure (aRequired, amountB)
  if useA = 0 ∨ useB = 0 then throw .depositAmountTooSmall
  let totalSupply ← add128 pool.lpSupply MINIMUM_LIQUIDITY
  let liquidityFromA ← checkedDiv (← mul128 useA totalSupply) effectiveA
  let liquidityFromB ← checkedDiv (← mul128 useB totalSupply) effectiveB
  let liquidity ← toU64 (min liquidityFromA liquidityFromB)
  if liquidity = 0 then throw .depositTooSmall
  require (liquidity ≥ minimumLpOut) .depositBelowMinimum
  depositAndMint pool depositor useA useB liquidity

/-- `withdraw_liquidity`: burns `amount` LP tokens for a proportional share of the effective
reserves. -/
def withdrawLiquidity (pool : Pool) (provider : Wallet) (amount minimumAOut minimumBOut : Nat) :
    Result (Pool × Wallet) := do
  let effectiveA ← sub64 pool.vaultA pool.owedA
  let effectiveB ← sub64 pool.vaultB pool.owedB
  let divisor ← add128 pool.lpSupply MINIMUM_LIQUIDITY
  let amountA ← toU64 (← checkedDiv (← mul128 amount effectiveA) divisor)
  let amountB ← toU64 (← checkedDiv (← mul128 amount effectiveB) divisor)
  require (amountA ≥ minimumAOut) .withdrawalBelowMinimum
  require (amountB ≥ minimumBOut) .withdrawalBelowMinimum
  let vaultA ← debit pool.vaultA amountA
  let walletA ← credit provider.a amountA
  let vaultB ← debit pool.vaultB amountB
  let walletB ← credit provider.b amountB
  let walletLp ← debit provider.lp amount
  let lpSupply ← debit pool.lpSupply amount
  pure ({ pool with vaultA, vaultB, lpSupply }, { a := walletA, b := walletB, lp := walletLp })

/-- The fee arithmetic at the top of `swap_tokens`: the fee (rounded up), the admin's slice of it
(rounded up), and the input left after the fee. -/
def feeSplit (config : Config) (input : Nat) : Result (Nat × Nat × Nat) := do
  let fee := divCeil (← mul128 input config.fee) BPS
  let adminPortion := divCeil (← mul128 fee config.adminShareBps) BPS
  let fee ← toU64 fee
  let adminPortion ← toU64 adminPortion
  let taxedInput ← sub64 input fee
  pure (fee, adminPortion, taxedInput)

/-- The constant-product output: `taxed_input * other_reserve / (this_reserve + taxed_input)`. -/
def swapOutput (thisReserve otherReserve taxedInput : Nat) : Result Nat := do
  let numerator ← mul128 taxedInput otherReserve
  let denominator ← add128 thisReserve taxedInput
  toU64 (← checkedDiv numerator denominator)

/-- `swap_tokens`. The trader pays `input` of one token and receives `output` of the other. -/
def swapTokens (config : Config) (pool : Pool) (trader : Wallet) (inputIsA : Bool)
    (input minimumOutput : Nat) : Result (Pool × Wallet) := do
  if inputIsA ∧ input > trader.a then throw .insufficientBalance
  if ¬inputIsA ∧ input > trader.b then throw .insufficientBalance
  let (_, adminPortion, taxedInput) ← feeSplit config input
  let effectiveA ← sub64 pool.vaultA pool.owedA
  let effectiveB ← sub64 pool.vaultB pool.owedB
  require (effectiveA > 0 ∧ effectiveB > 0) .emptyPoolReserve
  let (thisReserve, otherReserve) := if inputIsA then (effectiveA, effectiveB) else (effectiveB, effectiveA)
  let output ← swapOutput thisReserve otherReserve taxedInput
  require (output ≥ minimumOutput) .slippageExceeded
  let invariant ← mul128 effectiveA effectiveB
  let (pool, trader) ← if inputIsA then do
      let owedA ← add64 pool.owedA adminPortion
      let traderA ← debit trader.a input
      let vaultA ← credit pool.vaultA input
      let vaultB ← debit pool.vaultB output
      let traderB ← credit trader.b output
      pure ({ pool with owedA, vaultA, vaultB }, { trader with a := traderA, b := traderB })
    else do
      let owedB ← add64 pool.owedB adminPortion
      let traderB ← debit trader.b input
      let vaultB ← credit pool.vaultB input
      let vaultA ← debit pool.vaultA output
      let traderA ← credit trader.a output
      pure ({ pool with owedB, vaultA, vaultB }, { trader with a := traderA, b := traderB })
  let effectiveAAfter ← sub64 pool.vaultA pool.owedA
  let effectiveBAfter ← sub64 pool.vaultB pool.owedB
  let newInvariant ← mul128 effectiveAAfter effectiveBAfter
  require (newInvariant ≥ invariant) .invariantViolated
  pure (pool, trader)

/-- `claim_admin_fees`: pays the admin what the pool owes them and zeroes the claims. -/
def claimAdminFees (pool : Pool) (admin : Wallet) : Result (Pool × Wallet) := do
  if pool.owedA = 0 ∧ pool.owedB = 0 then throw .nothingToClaim
  let (vaultA, adminA) ← if pool.owedA > 0 then do
      pure (← debit pool.vaultA pool.owedA, ← credit admin.a pool.owedA)
    else pure (pool.vaultA, admin.a)
  let (vaultB, adminB) ← if pool.owedB > 0 then do
      pure (← debit pool.vaultB pool.owedB, ← credit admin.b pool.owedB)
    else pure (pool.vaultB, admin.b)
  pure ({ pool with vaultA, vaultB, owedA := 0, owedB := 0 }, { admin with a := adminA, b := adminB })

end TokenSwap
