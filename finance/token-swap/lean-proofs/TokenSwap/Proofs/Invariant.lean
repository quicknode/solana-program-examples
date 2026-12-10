import TokenSwap.Proofs.Swap
import TokenSwap.Proofs.Liquidity

/-!
# Every handler keeps a pool valid

`Pool.Inv` (`u64` vaults, the admin owed no more than each vault holds, both effective reserves
non-empty) holds once `initialize_pool` succeeds, and every successful handler keeps it, as
does any ordinary token transfer straight into a reserve. So no sequence of deposits,
withdrawals, swaps, fee claims and transfers can empty a pool's effective reserves or leave
the admin a claim the vault cannot pay.
-/

namespace TokenSwap

theorem initializePool_inv (creator creator' : Wallet) (amountA amountB : Nat) (pool : Pool)
    (h : initializePool creator amountA amountB = .ok (pool, creator')) : pool.Inv := by
  unfold initializePool depositAndMint initialLpAmount at h
  ok_facts h
  all_goals
    try subst pool
    constructor <;> (try simp only [Pool.effectiveA, Pool.effectiveB]) <;> omega

theorem depositLiquidity_inv (pool pool' : Pool) (depositor depositor' : Wallet)
    (amountA amountB minimumLpOut : Nat) (hp : pool.Inv)
    (h : depositLiquidity pool depositor amountA amountB minimumLpOut = .ok (pool', depositor')) :
    pool'.Inv := by
  have := hp.owedA_le; have := hp.owedB_le; have := hp.effectiveA_pos; have := hp.effectiveB_pos
  have := hp.vaultA_lt; have := hp.vaultB_lt
  simp only [Pool.effectiveA, Pool.effectiveB] at *
  unfold depositLiquidity depositAndMint at h
  ok_facts h
  all_goals
    try subst pool'
    -- Name the clamp quotients, so `omega` treats each as one non-negative number.
    try generalize amountA * (pool.vaultB - pool.owedB) / (pool.vaultA - pool.owedA) = bRequired at *
    try generalize amountB * (pool.vaultA - pool.owedA) / (pool.vaultB - pool.owedB) = aRequired at *
    constructor <;> (try simp only [Pool.effectiveA, Pool.effectiveB]) <;> omega

theorem withdrawLiquidity_inv (pool pool' : Pool) (provider provider' : Wallet)
    (amount minimumAOut minimumBOut : Nat) (hp : pool.Inv)
    (h : withdrawLiquidity pool provider amount minimumAOut minimumBOut = .ok (pool', provider')) :
    pool'.Inv := by
  have := hp.owedA_le; have := hp.owedB_le; have eA := hp.effectiveA_pos
  have eB := hp.effectiveB_pos; have := hp.vaultA_lt; have := hp.vaultB_lt
  simp only [Pool.effectiveA, Pool.effectiveB] at *
  unfold withdrawLiquidity at h
  ok_facts h
  all_goals
    try subst pool'
    have wA := withdrawShare_lt amount (pool.vaultA - pool.owedA) pool.lpSupply eA (by omega)
    have wB := withdrawShare_lt amount (pool.vaultB - pool.owedB) pool.lpSupply eB (by omega)
    generalize amount * (pool.vaultA - pool.owedA) / (pool.lpSupply + MINIMUM_LIQUIDITY) = outA at *
    generalize amount * (pool.vaultB - pool.owedB) / (pool.lpSupply + MINIMUM_LIQUIDITY) = outB at *
    constructor <;> (try simp only [Pool.effectiveA, Pool.effectiveB]) <;> omega

/-- A swap that succeeds had room for the input in the input vault: otherwise the token program
rejects the transfer. -/
theorem swapTokens_room (config : Config) (pool pool' : Pool) (trader trader' : Wallet)
    (inputIsA : Bool) (input minimumOutput : Nat)
    (h : swapTokens config pool trader inputIsA input minimumOutput = .ok (pool', trader')) :
    (if inputIsA then pool.vaultA else pool.vaultB) + input < u64Limit := by
  unfold swapTokens feeSplit swapOutput at h
  cases inputIsA <;> simp only [Bool.false_eq_true, false_and, true_and, not_false_eq_true,
      not_true_eq_false, ↓reduceIte] at h ⊢ <;> ok_facts h <;> omega

theorem swapTokens_inv (config : Config) (pool pool' : Pool) (trader trader' : Wallet)
    (inputIsA : Bool) (input minimumOutput : Nat) (hc : config.Valid) (hp : pool.Inv)
    (h : swapTokens config pool trader inputIsA input minimumOutput = .ok (pool', trader')) :
    pool'.Inv := by
  have hroom := swapTokens_room config pool pool' trader trader' inputIsA input minimumOutput h
  have hi : input < u64Limit := by cases inputIsA <;> simp at hroom <;> omega
  rw [swapTokens_eq_spec config pool trader inputIsA input minimumOutput hc hp hi hroom] at h
  have := hp.owedA_le; have := hp.owedB_le; have eA := hp.effectiveA_pos
  have eB := hp.effectiveB_pos; have := hp.vaultA_lt; have := hp.vaultB_lt
  have hf := tradingFee_le config hc input
  have ha := adminPortion_le config hc (tradingFee config input)
  have oAB := constantProductOut_lt pool.effectiveA pool.effectiveB
    (input - tradingFee config input) eA eB
  have oBA := constantProductOut_lt pool.effectiveB pool.effectiveA
    (input - tradingFee config input) eB eA
  simp only [Pool.effectiveA, Pool.effectiveB] at *
  unfold swapSpec at h
  cases inputIsA <;>
    simp only [require, debit, credit, Bool.false_eq_true, false_and, true_and,
      not_false_eq_true, not_true_eq_false, ↓reduceIte] at h hroom <;>
    repeat' (first | (split at h) | (split at *))
  all_goals simp_all [throw, throwThe, MonadExceptOf.throw, bind, Except.bind, pure, Except.pure]
  all_goals
    obtain ⟨rfl, -⟩ := h
    constructor <;> simp only [Pool.effectiveA, Pool.effectiveB] <;> omega

theorem claimAdminFees_inv (pool pool' : Pool) (admin admin' : Wallet) (hp : pool.Inv)
    (h : claimAdminFees pool admin = .ok (pool', admin')) : pool'.Inv := by
  have := hp.owedA_le; have := hp.owedB_le; have := hp.effectiveA_pos; have := hp.effectiveB_pos
  have := hp.vaultA_lt; have := hp.vaultB_lt
  simp only [Pool.effectiveA, Pool.effectiveB] at *
  unfold claimAdminFees at h
  simp only [debit, credit] at h
  repeat' (first | (split at h) | (split at *))
  all_goals simp_all [throw, throwThe, MonadExceptOf.throw, bind, Except.bind, pure, Except.pure]
  all_goals
    obtain ⟨rfl, -⟩ := h
    constructor <;> simp only [Pool.effectiveA, Pool.effectiveB] <;> omega

/-- An ordinary token transfer straight into a reserve, outside this program. Anyone can send
tokens to `pool_a` or `pool_b`, and anyone can create them with tokens in them before the pool
opens. A pool opened on reserves holding `d` tokens ends in the same state as one opened on
empty reserves and then sent `d`: `initialize_pool` prices the creator's LP tokens from their
deposit alone. So this step also covers pools whose reserves existed before they opened. -/
def transferIn (pool : Pool) (toA : Bool) (amount : Nat) : Result Pool :=
  if toA then do
    let vaultA ← credit pool.vaultA amount
    pure { pool with vaultA }
  else do
    let vaultB ← credit pool.vaultB amount
    pure { pool with vaultB }

theorem transferIn_inv (pool pool' : Pool) (toA : Bool) (amount : Nat) (hp : pool.Inv)
    (h : transferIn pool toA amount = .ok pool') : pool'.Inv := by
  have := hp.owedA_le; have := hp.owedB_le; have := hp.effectiveA_pos; have := hp.effectiveB_pos
  have := hp.vaultA_lt; have := hp.vaultB_lt
  simp only [Pool.effectiveA, Pool.effectiveB] at *
  unfold transferIn credit at h
  cases toA <;> simp only [Bool.false_eq_true, ite_false, ite_true] at h <;> split at h <;>
    simp_all [bind, Except.bind, pure, Except.pure] <;> subst pool' <;>
    constructor <;> simp only [Pool.effectiveA, Pool.effectiveB] <;> omega

/-- One successful instruction on an existing pool, or a transfer straight into a reserve. -/
inductive Step (config : Config) : Pool → Pool → Prop where
  | deposit (pool pool' : Pool) (w w' : Wallet) (amountA amountB minimumLpOut : Nat) :
      depositLiquidity pool w amountA amountB minimumLpOut = .ok (pool', w') → Step config pool pool'
  | withdraw (pool pool' : Pool) (w w' : Wallet) (amount minimumAOut minimumBOut : Nat) :
      withdrawLiquidity pool w amount minimumAOut minimumBOut = .ok (pool', w') → Step config pool pool'
  | swap (pool pool' : Pool) (w w' : Wallet) (inputIsA : Bool) (input minimumOutput : Nat) :
      swapTokens config pool w inputIsA input minimumOutput = .ok (pool', w') → Step config pool pool'
  | claim (pool pool' : Pool) (w w' : Wallet) :
      claimAdminFees pool w = .ok (pool', w') → Step config pool pool'
  | transfer (pool pool' : Pool) (toA : Bool) (amount : Nat) :
      transferIn pool toA amount = .ok pool' → Step config pool pool'

/-- Every pool state a pool can reach: opened by `initialize_pool`, then any number of steps. -/
inductive Reachable (config : Config) : Pool → Prop where
  | init (creator creator' : Wallet) (amountA amountB : Nat) (pool : Pool) :
      initializePool creator amountA amountB = .ok (pool, creator') → Reachable config pool
  | step (pool pool' : Pool) : Reachable config pool → Step config pool pool' → Reachable config pool'

/-- **Every reachable pool is valid**, whoever calls which handler in whatever order, and
whatever anyone sends straight into the reserves. -/
theorem reachable_inv (config : Config) (hc : config.Valid) (pool : Pool)
    (h : Reachable config pool) : pool.Inv := by
  induction h with
  | init creator creator' amountA amountB pool h => exact initializePool_inv creator creator' amountA amountB pool h
  | step pool pool' _ hs ih =>
    cases hs with
    | deposit w w' a b m h => exact depositLiquidity_inv pool pool' w w' a b m ih h
    | withdraw w w' a ma mb h => exact withdrawLiquidity_inv pool pool' w w' a ma mb ih h
    | swap w w' d i m h => exact swapTokens_inv config pool pool' w w' d i m hc ih h
    | claim w w' h => exact claimAdminFees_inv pool pool' w w' ih h
    | transfer t a h => exact transferIn_inv pool pool' t a ih h

/-- So on every reachable pool, a swap whose input fits in the input vault can only fail with
`InsufficientBalance`, `SlippageExceeded` or a token-program error: its `MathOverflow`,
`EmptyPoolReserve` and `InvariantViolated` checks never fire. -/
theorem reachable_swap_failures (config : Config) (hc : config.Valid) (pool : Pool)
    (hr : Reachable config pool) (trader : Wallet) (inputIsA : Bool) (input minimumOutput : Nat)
    (hi : input < u64Limit)
    (hroom : (if inputIsA then pool.vaultA else pool.vaultB) + input < u64Limit) (e : Failure)
    (he : swapTokens config pool trader inputIsA input minimumOutput = .error e) :
    e = .insufficientBalance ∨ e = .slippageExceeded ∨ e = .tokenProgram :=
  swapTokens_failures config pool trader inputIsA input minimumOutput hc
    (reachable_inv config hc pool hr) hi hroom e he

end TokenSwap
