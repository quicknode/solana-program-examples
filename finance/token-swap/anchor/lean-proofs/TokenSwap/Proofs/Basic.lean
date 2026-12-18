import TokenSwap.Program

/-!
# When each checked operation succeeds

One `iff` per primitive of `TokenSwap.Rust`, so a proof about a handler can turn
`handler … = .ok result` into the facts each step needed.
-/

namespace TokenSwap

theorem bind_eq_ok {α β : Type} (x : Result α) (f : α → Result β) (b : β) :
    x >>= f = .ok b ↔ ∃ a, x = .ok a ∧ f a = .ok b := by
  cases x <;> simp [bind, Except.bind]

theorem pure_eq_ok {α : Type} (a b : α) : (pure a : Result α) = .ok b ↔ a = b := by
  simp [pure, Except.pure]

theorem throw_eq_ok {α : Type} (e : Failure) (b : α) : (throw e : Result α) = .ok b ↔ False := by
  simp [throw, throwThe, MonadExceptOf.throw]

theorem map_eq_ok {α β : Type} (f : α → β) (x : Result α) (b : β) :
    f <$> x = .ok b ↔ ∃ a, x = .ok a ∧ f a = b := by
  cases x <;> simp [Functor.map, Except.map]

theorem mul128_eq_ok {a b r : Nat} : mul128 a b = .ok r ↔ r = a * b ∧ a * b < u128Limit := by
  unfold mul128; split <;> (simp_all; try omega)

theorem add128_eq_ok {a b r : Nat} : add128 a b = .ok r ↔ r = a + b ∧ a + b < u128Limit := by
  unfold add128; split <;> (simp_all; try omega)

theorem add64_eq_ok {a b r : Nat} : add64 a b = .ok r ↔ r = a + b ∧ a + b < u64Limit := by
  unfold add64; split <;> (simp_all; try omega)

theorem sub64_eq_ok {a b r : Nat} : sub64 a b = .ok r ↔ r = a - b ∧ b ≤ a := by
  unfold sub64; split <;> (simp_all; try omega)

theorem checkedDiv_eq_ok {a b r : Nat} : checkedDiv a b = .ok r ↔ r = a / b ∧ 0 < b := by
  unfold checkedDiv; split <;> (simp_all [Nat.pos_iff_ne_zero]; try omega)

theorem toU64_eq_ok {a r : Nat} : toU64 a = .ok r ↔ r = a ∧ a < u64Limit := by
  unfold toU64; split <;> (simp_all; try omega)

theorem debit_eq_ok {balance amount r : Nat} :
    debit balance amount = .ok r ↔ r = balance - amount ∧ amount ≤ balance := by
  unfold debit; split <;> (simp_all; try omega)

theorem credit_eq_ok {balance amount r : Nat} :
    credit balance amount = .ok r ↔ r = balance + amount ∧ balance + amount < u64Limit := by
  unfold credit; split <;> (simp_all; try omega)

theorem require_eq_ok {c : Prop} [Decidable c] {f : Failure} {u : Unit} :
    require c f = .ok u ↔ c := by
  unfold require; split <;> simp_all

theorem ite_eq_ok {α : Type} {c : Prop} [Decidable c] {x y : Result α} {a : α} :
    (if c then x else y) = .ok a ↔ (c ∧ x = .ok a) ∨ (¬c ∧ y = .ok a) := by
  by_cases h : c <;> simp [h]

/-- Turns `h : handler … = .ok result` into one hypothesis per fact the handler checked, and
substitutes the intermediate values. -/
macro "ok_facts" h:ident : tactic => `(tactic| (
  simp only [bind_eq_ok, map_eq_ok, ite_eq_ok, throw_eq_ok, pure_eq_ok, require_eq_ok,
    mul128_eq_ok, add128_eq_ok, add64_eq_ok, sub64_eq_ok, checkedDiv_eq_ok, toU64_eq_ok,
    debit_eq_ok, credit_eq_ok, exists_false, false_and, and_false, false_or, or_false,
    and_assoc, exists_eq_left, exists_and_left, exists_eq_left', Prod.exists, Prod.mk.injEq,
    exists_prop] at $h:ident
  repeat' (first | (obtain ⟨_, $h:ident⟩ := ($h:ident : And _ _)) | (obtain ⟨_, $h:ident⟩ := ($h:ident : Exists _)) | (rcases ($h:ident : Or _ _) with ($h:ident | $h:ident)))
  try subst_vars))

/-! Rewrites for a step known to succeed. -/

@[simp] theorem ok_bind {α β : Type} (a : α) (f : α → Result β) :
    (Except.ok a : Result α) >>= f = f a := rfl

@[simp] theorem map_ok {α β : Type} (f : α → β) (a : α) :
    (f <$> (Except.ok a : Result α)) = .ok (f a) := rfl

@[simp] theorem map_throw {α β : Type} (f : α → β) (e : Failure) :
    (f <$> (throw e : Result α)) = throw e := rfl

@[simp] theorem error_bind {α β : Type} (e : Failure) (f : α → Result β) :
    (Except.error e : Result α) >>= f = .error e := rfl

@[simp] theorem map_error {α β : Type} (f : α → β) (e : Failure) :
    (f <$> (Except.error e : Result α)) = .error e := rfl

@[simp] theorem throw_bind {α β : Type} (e : Failure) (f : α → Result β) :
    (throw e : Result α) >>= f = throw e := rfl

theorem mul128_of_lt {a b : Nat} (h : a * b < u128Limit) : mul128 a b = .ok (a * b) := by
  simp [mul128, h]
theorem add128_of_lt {a b : Nat} (h : a + b < u128Limit) : add128 a b = .ok (a + b) := by
  simp [add128, h]
theorem add64_of_lt {a b : Nat} (h : a + b < u64Limit) : add64 a b = .ok (a + b) := by
  simp [add64, h]
theorem sub64_of_le {a b : Nat} (h : b ≤ a) : sub64 a b = .ok (a - b) := by
  simp [sub64, h]
theorem checkedDiv_of_pos {a b : Nat} (h : 0 < b) : checkedDiv a b = .ok (a / b) := by
  simp [checkedDiv, Nat.pos_iff_ne_zero.1 h]
theorem toU64_of_lt {a : Nat} (h : a < u64Limit) : toU64 a = .ok a := by
  simp [toU64, h]
theorem debit_of_le {balance amount : Nat} (h : amount ≤ balance) :
    debit balance amount = .ok (balance - amount) := by
  simp [debit, h]
theorem credit_of_lt {balance amount : Nat} (h : balance + amount < u64Limit) :
    credit balance amount = .ok (balance + amount) := by
  simp [credit, h]
theorem require_of {c : Prop} [Decidable c] {f : Failure} (h : c) : require c f = .ok () := by
  simp [require, h]

end TokenSwap
