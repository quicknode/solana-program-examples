import TokenSwap.Math

/-!
# `integer_sqrt` is the exact floor square root, for every `u128`

The Kani harness checks this for `n ≤ 255`; here it is proved for every natural number.
-/

namespace TokenSwap

private theorem sq_nonneg_int (z : Int) : 0 ≤ z * z := by
  rcases Int.le_total 0 z with h | h
  · exact Int.mul_nonneg h h
  · exact Int.mul_nonneg_of_nonpos_of_nonpos h h

/-- AM-GM in the form Newton's step needs: `4·x·(q+1) ≤ (x+q+1)²`. -/
private theorem four_mul_le_sq (x q : Nat) : 4 * (x * (q + 1)) ≤ (x + q + 1) * (x + q + 1) := by
  have h := sq_nonneg_int ((x : Int) - q - 1)
  have : (4 * (x * (q + 1)) : Int) ≤ (x + q + 1) * (x + q + 1) := by grind
  exact_mod_cast this

/-- A Newton step never lands below the floor square root. -/
private theorem newton_step_above (n x : Nat) (hx : 0 < x) :
    n < ((x + n / x) / 2 + 1) * ((x + n / x) / 2 + 1) := by
  have h1 : n < x * (n / x + 1) := by
    have := Nat.lt_mul_div_succ n hx
    simpa [Nat.mul_comm] using this
  have h2 := four_mul_le_sq x (n / x)
  have h3 : x + n / x + 1 ≤ 2 * ((x + n / x) / 2 + 1) := by omega
  have h4 := Nat.mul_le_mul h3 h3
  generalize (x + n / x) / 2 + 1 = y at h4 ⊢
  generalize x * (n / x + 1) = m at h1 h2
  generalize (x + n / x + 1) * (x + n / x + 1) = s at h2 h4
  have : 2 * y * (2 * y) = 4 * (y * y) := by grind
  omega

/-- If a Newton step does not go down, `x` is already at or below the square root. -/
private theorem sq_le_of_step_not_lt (n x : Nat) (hx : 0 < x) (h : ¬ (x + n / x) / 2 < x) :
    x * x ≤ n := by
  apply Nat.le_of_not_lt
  intro hn
  have : n / x < x := (Nat.div_lt_iff_lt_mul hx).2 hn
  omega

theorem sqrtLoop_spec (n x : Nat) (hn : 0 < n) (hx : 0 < x) (hgt : n < (x + 1) * (x + 1)) :
    sqrtLoop n x ((x + n / x) / 2) * sqrtLoop n x ((x + n / x) / 2) ≤ n ∧
      n < (sqrtLoop n x ((x + n / x) / 2) + 1) * (sqrtLoop n x ((x + n / x) / 2) + 1) := by
  rw [sqrtLoop]
  split
  · next hlt =>
    have hy := newton_step_above n x hx
    have hy0 : 0 < (x + n / x) / 2 := by
      apply Nat.pos_of_ne_zero
      intro h0
      rw [h0] at hy
      omega
    exact sqrtLoop_spec n _ hn hy0 hy
  · next hge => exact ⟨sq_le_of_step_not_lt n x hx hge, hgt⟩
termination_by x
decreasing_by assumption

/-- `integer_sqrt n` is the largest `s` with `s * s ≤ n`. -/
theorem integerSqrt_spec (n : Nat) :
    integerSqrt n * integerSqrt n ≤ n ∧ n < (integerSqrt n + 1) * (integerSqrt n + 1) := by
  unfold integerSqrt
  split
  · next h =>
    constructor
    · rcases (by omega : n = 0 ∨ n = 1) with rfl | rfl <;> decide
    · have : n ≤ n * n + n := Nat.le_add_left n (n * n)
      have : n < (n + 1) * (n + 1) := by
        rw [Nat.add_mul, Nat.mul_add]; omega
      exact this
  · next h =>
    have hstart : divCeil n 2 = (n + n / n) / 2 := by
      rw [Nat.div_self (by omega)]; unfold divCeil; omega
    rw [hstart]
    apply sqrtLoop_spec n n (by omega) (by omega)
    rw [Nat.add_mul, Nat.mul_add]; omega

/-- So it agrees with any other floor square root: it is unique. -/
theorem integerSqrt_eq_of_bounds (n s : Nat) (h1 : s * s ≤ n) (h2 : n < (s + 1) * (s + 1)) :
    integerSqrt n = s := by
  obtain ⟨g1, g2⟩ := integerSqrt_spec n
  apply Nat.le_antisymm
  · apply Nat.le_of_lt_succ
    apply Nat.lt_of_not_le
    intro hle
    have : (s + 1) * (s + 1) ≤ integerSqrt n * integerSqrt n := Nat.mul_le_mul hle hle
    omega
  · apply Nat.le_of_lt_succ
    apply Nat.lt_of_not_le
    intro hle
    have : (integerSqrt n + 1) * (integerSqrt n + 1) ≤ s * s := Nat.mul_le_mul hle hle
    omega

end TokenSwap
