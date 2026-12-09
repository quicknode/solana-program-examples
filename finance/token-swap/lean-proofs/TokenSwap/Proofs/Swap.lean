import TokenSwap.Proofs.Fees

/-!
# Swaps

The constant-product output never empties the other side, never decreases `k`, and, under the
bounds a real pool always meets, `swap_tokens` cannot fail with `MathOverflow`,
`EmptyPoolReserve` or `InvariantViolated`: those checks are unreachable.
The Kani harness checks `k` for reserves up to 63; these hold for every `u64`.
-/

namespace TokenSwap

/-- `floor(t·o / (r+t))` units out of reserve `o`, for `t` in on reserve `r`. -/
def constantProductOut (thisReserve otherReserve taxedInput : Nat) : Nat :=
  taxedInput * otherReserve / (thisReserve + taxedInput)

theorem constantProductOut_le (r o t : Nat) : constantProductOut r o t ≤ o := by
  unfold constantProductOut
  rcases Nat.eq_zero_or_pos (r + t) with h | h
  · rw [h, Nat.div_zero]; exact Nat.zero_le o
  · apply Nat.div_le_of_le_mul
    rw [Nat.mul_comm (r + t), Nat.mul_comm t]
    exact Nat.mul_le_mul_left o (Nat.le_add_left t r)

/-- A swap into a non-empty pool never pays out the whole other reserve. -/
theorem constantProductOut_lt (r o t : Nat) (hr : 0 < r) (ho : 0 < o) :
    constantProductOut r o t < o := by
  unfold constantProductOut
  apply (Nat.div_lt_iff_lt_mul (by omega)).2
  rw [Nat.mul_comm t o]
  exact (Nat.mul_lt_mul_left ho).2 (by omega)

/-- `k` never decreases, before the fee is even counted: `(r + t)(o - out) ≥ r·o`. -/
theorem constantProduct_k (r o t : Nat) :
    r * o ≤ (r + t) * (o - constantProductOut r o t) := by
  unfold constantProductOut
  have h1 := Nat.div_mul_le_self (t * o) (r + t)
  generalize t * o / (r + t) = d at h1 ⊢
  rw [Nat.mul_sub, Nat.add_mul, Nat.mul_comm (r + t) d]
  omega

/-- The part of the fee that stays in the pool only adds to `k`. -/
theorem constantProduct_k_with_fee (r o t keep : Nat) :
    r * o ≤ (r + t + keep) * (o - constantProductOut r o t) :=
  Nat.le_trans (constantProduct_k r o t)
    (Nat.mul_le_mul_right _ (Nat.le_add_right _ _))

theorem mul_lt_u128 {a b : Nat} (ha : a < u64Limit) (hb : b < u64Limit) : a * b < u128Limit := by
  have : a * b < u64Limit * u64Limit := Nat.mul_lt_mul_of_lt_of_lt ha hb
  have : u64Limit * u64Limit = u128Limit := by decide
  omega

/-- `swap_tokens`' output arithmetic never overflows on `u64` reserves and input. -/
theorem swapOutput_eq (r o t : Nat) (hr : r < u64Limit) (ho : o < u64Limit) (ht : t < u64Limit)
    (hpos : 0 < r) : swapOutput r o t = .ok (constantProductOut r o t) := by
  have h1 := mul_lt_u128 ht ho
  have h2 : r + t < u128Limit := by
    have : 2 * u64Limit < u128Limit := by decide
    omega
  have h3 := constantProductOut_le r o t
  unfold constantProductOut at h3
  simp only [swapOutput, mul128_of_lt h1, ok_bind, add128_of_lt h2,
    checkedDiv_of_pos (show 0 < r + t by omega), toU64_of_lt (show t * o / (r + t) < u64Limit by omega)]
  rfl

/-- The bounds every live pool meets: `u64` balances, the admin owed no more than each vault
holds, and both effective reserves non-empty. -/
structure Pool.Inv (pool : Pool) : Prop where
  owedA_le : pool.owedA ≤ pool.vaultA
  owedB_le : pool.owedB ≤ pool.vaultB
  effectiveA_pos : 0 < pool.effectiveA
  effectiveB_pos : 0 < pool.effectiveB
  vaultA_lt : pool.vaultA < u64Limit
  vaultB_lt : pool.vaultB < u64Limit

/-- What `swap_tokens` does once its unreachable checks are removed: the balance check, the
slippage check and the token transfers. -/
def swapSpec (config : Config) (pool : Pool) (trader : Wallet) (inputIsA : Bool)
    (input minimumOutput : Nat) : Result (Pool × Wallet) := do
  if inputIsA ∧ input > trader.a then throw .insufficientBalance
  if ¬inputIsA ∧ input > trader.b then throw .insufficientBalance
  let fee := tradingFee config input
  let admin := adminPortion config fee
  let taxedInput := input - fee
  let output := if inputIsA then constantProductOut pool.effectiveA pool.effectiveB taxedInput
    else constantProductOut pool.effectiveB pool.effectiveA taxedInput
  require (output ≥ minimumOutput) .slippageExceeded
  if inputIsA then do
    let traderA ← debit trader.a input
    let vaultA ← credit pool.vaultA input
    let vaultB ← debit pool.vaultB output
    let traderB ← credit trader.b output
    pure ({ pool with owedA := pool.owedA + admin, vaultA, vaultB },
      { trader with a := traderA, b := traderB })
  else do
    let traderB ← debit trader.b input
    let vaultB ← credit pool.vaultB input
    let vaultA ← debit pool.vaultA output
    let traderA ← credit trader.a output
    pure ({ pool with owedB := pool.owedB + admin, vaultA, vaultB },
      { trader with a := traderA, b := traderB })

private theorem swapTokens_eq_spec_true (config : Config) (pool : Pool) (trader : Wallet)
    (input minimumOutput : Nat) (hc : config.Valid) (hp : pool.Inv) (hi : input < u64Limit)
    (hroom : pool.vaultA + input < u64Limit) :
    swapTokens config pool trader true input minimumOutput =
      swapSpec config pool trader true input minimumOutput := by
  unfold swapTokens swapSpec
  by_cases hb : input > trader.a
  · simp [hb]
  · have hfs := feeSplit_eq config hc input hi
    have hf := tradingFee_le config hc input
    have ha := adminPortion_le config hc (tradingFee config input)
    have eA := hp.effectiveA_pos
    have eB := hp.effectiveB_pos
    have vA := hp.vaultA_lt
    have vB := hp.vaultB_lt
    have oA := hp.owedA_le
    have oB := hp.owedB_le
    simp only [Pool.effectiveA, Pool.effectiveB] at eA eB ⊢
    have hout := swapOutput_eq (pool.vaultA - pool.owedA) (pool.vaultB - pool.owedB)
      (input - tradingFee config input) (by omega) (by omega) (by omega) eA
    have hlt := constantProductOut_lt (pool.vaultA - pool.owedA) (pool.vaultB - pool.owedB)
      (input - tradingFee config input) eA eB
    have hk := constantProduct_k_with_fee (pool.vaultA - pool.owedA) (pool.vaultB - pool.owedB)
      (input - tradingFee config input) (tradingFee config input - adminPortion config (tradingFee config input))
    generalize constantProductOut (pool.vaultA - pool.owedA) (pool.vaultB - pool.owedB)
      (input - tradingFee config input) = out at hout hlt hk
    generalize adminPortion config (tradingFee config input) = admin at hfs ha hk ⊢
    simp [hb, hfs, sub64_of_le oA, sub64_of_le oB, require_of (And.intro eA eB), hout]
    by_cases hs : minimumOutput ≤ out
    · simp only [require_of hs, ok_bind, mul128_of_lt (mul_lt_u128 (a := pool.vaultA - pool.owedA)
        (b := pool.vaultB - pool.owedB) (by omega) (by omega)),
        add64_of_lt (show pool.owedA + admin < u64Limit by omega),
        debit_of_le (show input ≤ trader.a by omega), credit_of_lt hroom,
        debit_of_le (show out ≤ pool.vaultB by omega)]
      by_cases hcr : trader.b + out < u64Limit
      · simp only [credit_of_lt hcr, ok_bind, sub64_of_le (show pool.owedA + admin ≤ pool.vaultA + input by omega),
          sub64_of_le (show pool.owedB ≤ pool.vaultB - out by omega),
          mul128_of_lt (mul_lt_u128 (a := pool.vaultA + input - (pool.owedA + admin))
            (b := pool.vaultB - out - pool.owedB) (by omega) (by omega))]
        have hk' : (pool.vaultA - pool.owedA) * (pool.vaultB - pool.owedB) ≤
            (pool.vaultA + input - (pool.owedA + admin)) * (pool.vaultB - out - pool.owedB) := by
          have e1 : pool.vaultA - pool.owedA + (input - tradingFee config input) + (tradingFee config input - admin)
              = pool.vaultA + input - (pool.owedA + admin) := by omega
          have e2 : pool.vaultB - pool.owedB - out = pool.vaultB - out - pool.owedB := by omega
          rw [← e1, ← e2]; exact hk
        simp only [require_of hk', map_ok]
      · simp [credit, hcr]
    · simp [require, hs]

private theorem swapTokens_eq_spec_false (config : Config) (pool : Pool) (trader : Wallet)
    (input minimumOutput : Nat) (hc : config.Valid) (hp : pool.Inv) (hi : input < u64Limit)
    (hroom : pool.vaultB + input < u64Limit) :
    swapTokens config pool trader false input minimumOutput =
      swapSpec config pool trader false input minimumOutput := by
  unfold swapTokens swapSpec
  simp only [Bool.false_eq_true, false_and, ↓reduceIte, not_false_eq_true, true_and]
  by_cases hb : input > trader.b
  · simp [hb]
  · have hfs := feeSplit_eq config hc input hi
    have hf := tradingFee_le config hc input
    have ha := adminPortion_le config hc (tradingFee config input)
    have eA := hp.effectiveA_pos
    have eB := hp.effectiveB_pos
    have vA := hp.vaultA_lt
    have vB := hp.vaultB_lt
    have oA := hp.owedA_le
    have oB := hp.owedB_le
    simp only [Pool.effectiveA, Pool.effectiveB] at eA eB ⊢
    have hout := swapOutput_eq (pool.vaultB - pool.owedB) (pool.vaultA - pool.owedA)
      (input - tradingFee config input) (by omega) (by omega) (by omega) eB
    have hlt := constantProductOut_lt (pool.vaultB - pool.owedB) (pool.vaultA - pool.owedA)
      (input - tradingFee config input) eB eA
    have hk := constantProduct_k_with_fee (pool.vaultB - pool.owedB) (pool.vaultA - pool.owedA)
      (input - tradingFee config input) (tradingFee config input - adminPortion config (tradingFee config input))
    obtain ⟨out, hO⟩ : ∃ out, constantProductOut (pool.vaultB - pool.owedB) (pool.vaultA - pool.owedA)
      (input - tradingFee config input) = out := ⟨_, rfl⟩
    simp only [hO] at hout hlt hk ⊢
    generalize adminPortion config (tradingFee config input) = admin at hfs ha hk ⊢
    simp [hb, hfs, sub64_of_le oA, sub64_of_le oB, require_of (And.intro eA eB), hout]
    by_cases hs : minimumOutput ≤ out
    · simp only [require_of hs, ok_bind, mul128_of_lt (mul_lt_u128 (a := pool.vaultA - pool.owedA)
        (b := pool.vaultB - pool.owedB) (by omega) (by omega)),
        add64_of_lt (show pool.owedB + admin < u64Limit by omega),
        debit_of_le (show input ≤ trader.b by omega), credit_of_lt hroom,
        debit_of_le (show out ≤ pool.vaultA by omega)]
      by_cases hcr : trader.a + out < u64Limit
      · simp only [credit_of_lt hcr, ok_bind, sub64_of_le (show pool.owedB + admin ≤ pool.vaultB + input by omega),
          sub64_of_le (show pool.owedA ≤ pool.vaultA - out by omega),
          mul128_of_lt (mul_lt_u128 (a := pool.vaultA - out - pool.owedA)
            (b := pool.vaultB + input - (pool.owedB + admin)) (by omega) (by omega))]
        have hk' : (pool.vaultA - pool.owedA) * (pool.vaultB - pool.owedB) ≤
            (pool.vaultA - out - pool.owedA) * (pool.vaultB + input - (pool.owedB + admin)) := by
          have e1 : pool.vaultB - pool.owedB + (input - tradingFee config input) + (tradingFee config input - admin)
              = pool.vaultB + input - (pool.owedB + admin) := by omega
          have e2 : pool.vaultA - pool.owedA - out = pool.vaultA - out - pool.owedA := by omega
          rw [Nat.mul_comm (pool.vaultA - pool.owedA), Nat.mul_comm (pool.vaultA - out - pool.owedA),
            ← e1, ← e2]
          exact hk
        simp only [require_of hk', map_ok]
      · simp [credit, hcr]
    · simp [require, hs]

/-- **`swap_tokens` cannot fail with `MathOverflow`, `EmptyPoolReserve` or `InvariantViolated`.**
On a pool that meets `Pool.Inv`, with a valid config and a `u64` input that fits in the input
vault, the handler is exactly `swapSpec`: its checked arithmetic never overflows and its onchain
`k` check always passes. -/
theorem swapTokens_eq_spec (config : Config) (pool : Pool) (trader : Wallet) (inputIsA : Bool)
    (input minimumOutput : Nat) (hc : config.Valid) (hp : pool.Inv) (hi : input < u64Limit)
    (hroom : (if inputIsA then pool.vaultA else pool.vaultB) + input < u64Limit) :
    swapTokens config pool trader inputIsA input minimumOutput =
      swapSpec config pool trader inputIsA input minimumOutput := by
  cases inputIsA
  · exact swapTokens_eq_spec_false config pool trader input minimumOutput hc hp hi hroom
  · exact swapTokens_eq_spec_true config pool trader input minimumOutput hc hp hi hroom

/-- The only ways such a swap can fail: the trader lacks the input, the output is below their
minimum, or a token account would overflow `u64`. -/
theorem swapTokens_failures (config : Config) (pool : Pool) (trader : Wallet) (inputIsA : Bool)
    (input minimumOutput : Nat) (hc : config.Valid) (hp : pool.Inv) (hi : input < u64Limit)
    (hroom : (if inputIsA then pool.vaultA else pool.vaultB) + input < u64Limit) (e : Failure)
    (he : swapTokens config pool trader inputIsA input minimumOutput = .error e) :
    e = .insufficientBalance ∨ e = .slippageExceeded ∨ e = .tokenProgram := by
  rw [swapTokens_eq_spec config pool trader inputIsA input minimumOutput hc hp hi hroom] at he
  cases inputIsA <;>
    simp only [swapSpec, require, debit, credit, Bool.false_eq_true, false_and, true_and,
      not_false_eq_true, not_true_eq_false, ↓reduceIte] at he <;>
    repeat' (first | (split at he) | (split at *))
  all_goals simp_all [throw, throwThe, MonadExceptOf.throw, bind, Except.bind, pure, Except.pure]

end TokenSwap
