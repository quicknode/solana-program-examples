import TokenSwap.Proofs.Basic

/-!
# Liquidity math

The LP arithmetic of `deposit_liquidity` and `withdraw_liquidity`, for every `u64` amount.
Here `supply` stands for `lp_supply + MINIMUM_LIQUIDITY`, the divisor both handlers use.
-/

namespace TokenSwap

/-- Burning at most the whole LP supply pays out strictly less than the reserve, so a withdrawal
never empties a pool: the 100 never-minted units keep a share of every reserve. -/
theorem withdrawShare_lt (amount reserve lpSupply : Nat) (hr : 0 < reserve) (h : amount ≤ lpSupply) :
    amount * reserve / (lpSupply + MINIMUM_LIQUIDITY) < reserve := by
  apply (Nat.div_lt_iff_lt_mul (by unfold MINIMUM_LIQUIDITY; omega)).2
  rw [Nat.mul_comm amount]
  exact (Nat.mul_lt_mul_left hr).2 (by unfold MINIMUM_LIQUIDITY; omega)

/-- **Depositing and then withdrawing never profits.** If a deposit of `a` into reserve `R` mints
`L ≤ a·supply / R` LP tokens (the bound `deposit_liquidity` computes), then burning those `L`
tokens straight away returns `L·(R+a) / (supply+L) ≤ a`. -/
theorem deposit_then_withdraw_le (a reserve supply minted : Nat) (hr : 0 < reserve)
    (hm : minted ≤ a * supply / reserve) :
    minted * (reserve + a) / (supply + minted) ≤ a := by
  have h1 : minted * reserve ≤ a * supply := (Nat.le_div_iff_mul_le hr).1 hm
  apply Nat.div_le_of_le_mul
  rw [Nat.mul_add, Nat.add_mul, Nat.mul_comm supply a]
  omega

/-- A deposit mints nothing exactly when the reserve exceeds `amount · supply`. `deposit_liquidity`
rejects that case with `DepositTooSmall`, so a donation that inflates the reserve makes small
deposits fail instead of silently minting zero. -/
theorem mint_eq_zero_iff (amount reserve supply : Nat) (hr : 0 < reserve) :
    amount * supply / reserve = 0 ↔ amount * supply < reserve := by
  rw [Nat.div_eq_zero_iff_lt hr]

/-- The pool-ratio clamp in `deposit_liquidity` never takes more of either token than offered:
when the B needed for all of `amountA` exceeds `amountB`, the A needed for `amountB` fits in
`amountA`. (The other branch takes `amountA` and a B amount it has just checked.) -/
theorem clampA_le (amountA amountB effA effB : Nat) (heffA : 0 < effA)
    (h : ¬ amountA * effB / effA ≤ amountB) : amountB * effA / effB ≤ amountA := by
  apply Nat.div_le_of_le_mul
  have h1 : amountB < amountA * effB / effA := Nat.lt_of_not_le h
  have h2 : amountA * effB / effA * effA ≤ amountA * effB := Nat.div_mul_le_self _ _
  have h3 : amountB * effA < amountA * effB / effA * effA := Nat.mul_lt_mul_of_pos_right h1 heffA
  rw [Nat.mul_comm effB amountA]
  omega

end TokenSwap
