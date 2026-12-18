import TokenSwap.Proofs.Invariant

/-!
# A deposit followed by a withdrawal returns no more than it put in
-/

namespace TokenSwap

/-- `deposit_then_withdraw_le` in the exact shape `withdraw_liquidity` computes after a deposit:
burning the `minted` LP tokens a wallet just received. -/
theorem withdraw_after_deposit_le (lp minted deposited vault owed lpSupply : Nat) (ho : owed ≤ vault)
    (hpos : 0 < vault - owed)
    (hm : minted ≤ deposited * (lpSupply + MINIMUM_LIQUIDITY) / (vault - owed)) :
    (lp + minted - lp) * (vault + deposited - owed) / (lpSupply + minted + MINIMUM_LIQUIDITY)
      ≤ deposited := by
  have h := deposit_then_withdraw_le deposited (vault - owed) (lpSupply + MINIMUM_LIQUIDITY) minted hpos hm
  rw [Nat.add_sub_cancel_left, Nat.sub_add_comm ho, Nat.add_right_comm lpSupply minted]
  exact h

/-- **Depositing and then withdrawing never profits.** A wallet that deposits into a valid pool
and then burns exactly the LP tokens that deposit minted gets back at most what it put in, of
each token. Rounding always favours the pool. -/
theorem deposit_then_withdraw_no_profit (pool p1 p2 : Pool) (w w1 w2 : Wallet)
    (amountA amountB minimumLpOut minimumAOut minimumBOut : Nat) (hp : pool.Inv)
    (hd : depositLiquidity pool w amountA amountB minimumLpOut = .ok (p1, w1))
    (hw : withdrawLiquidity p1 w1 (w1.lp - w.lp) minimumAOut minimumBOut = .ok (p2, w2)) :
    w2.a ≤ w.a ∧ w2.b ≤ w.b := by
  have oA := hp.owedA_le; have oB := hp.owedB_le; have eA := hp.effectiveA_pos
  have eB := hp.effectiveB_pos
  simp only [Pool.effectiveA, Pool.effectiveB] at *
  unfold depositLiquidity depositAndMint at hd
  unfold withdrawLiquidity at hw
  ok_facts hd
  all_goals
    try subst p1
    try subst w1
  all_goals ok_facts hw
  case inl =>
    have hA := withdraw_after_deposit_le w.lp _ amountA pool.vaultA pool.owedA pool.lpSupply oA eA
      (Nat.min_le_left (amountA * (pool.lpSupply + MINIMUM_LIQUIDITY) / (pool.vaultA - pool.owedA)) ((amountA * (pool.vaultB - pool.owedB) / (pool.vaultA - pool.owedA)) * (pool.lpSupply + MINIMUM_LIQUIDITY) / (pool.vaultB - pool.owedB)))
    have hB := withdraw_after_deposit_le w.lp _ (amountA * (pool.vaultB - pool.owedB) / (pool.vaultA - pool.owedA))
      pool.vaultB pool.owedB pool.lpSupply oB eB (Nat.min_le_right (amountA * (pool.lpSupply + MINIMUM_LIQUIDITY) / (pool.vaultA - pool.owedA)) ((amountA * (pool.vaultB - pool.owedB) / (pool.vaultA - pool.owedA)) * (pool.lpSupply + MINIMUM_LIQUIDITY) / (pool.vaultB - pool.owedB)))
    try subst w2
    constructor <;> dsimp only <;> omega
  case inr =>
    have hA := withdraw_after_deposit_le w.lp _ (amountB * (pool.vaultA - pool.owedA) / (pool.vaultB - pool.owedB))
      pool.vaultA pool.owedA pool.lpSupply oA eA (Nat.min_le_left ((amountB * (pool.vaultA - pool.owedA) / (pool.vaultB - pool.owedB)) * (pool.lpSupply + MINIMUM_LIQUIDITY) / (pool.vaultA - pool.owedA)) (amountB * (pool.lpSupply + MINIMUM_LIQUIDITY) / (pool.vaultB - pool.owedB)))
    have hB := withdraw_after_deposit_le w.lp _ amountB pool.vaultB pool.owedB pool.lpSupply oB eB
      (Nat.min_le_right ((amountB * (pool.vaultA - pool.owedA) / (pool.vaultB - pool.owedB)) * (pool.lpSupply + MINIMUM_LIQUIDITY) / (pool.vaultA - pool.owedA)) (amountB * (pool.lpSupply + MINIMUM_LIQUIDITY) / (pool.vaultB - pool.owedB)))
    try subst w2
    constructor <;> dsimp only <;> omega
end TokenSwap
