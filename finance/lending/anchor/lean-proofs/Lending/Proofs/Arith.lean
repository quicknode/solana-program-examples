import Lending.Proofs.Total

/-!
# Rounding facts

The facts about floor and ceiling division the proofs use. `ceil(x / d)` is written as the Rust
computes it, `(x + (d - 1)) / d`.
-/

namespace Lending

theorem fixedPointScale_pos : 0 < fixedPointScale := Nat.pow_pos (by decide)

theorem bpsDenominator_pos : 0 < bpsDenominator := by decide

/-- Ceiling division is monotone. -/
theorem ceil_div_mono {a b d : Nat} (h : a ≤ b) : (a + (d - 1)) / d ≤ (b + (d - 1)) / d :=
  Nat.div_le_div_right (by omega)

/-- The ceiling, times the divisor, covers the dividend. -/
theorem le_ceil_mul {x d : Nat} (hd : 0 < d) : x ≤ (x + (d - 1)) / d * d := by
  have h1 := Nat.div_add_mod (x + (d - 1)) d
  have h2 := Nat.mod_lt (x + (d - 1)) hd
  rw [Nat.mul_comm]; omega

/-- The ceiling is below the dividend plus one, times the divisor. -/
theorem ceil_mul_lt {x d : Nat} (hd : 0 < d) : (x + (d - 1)) / d * d < x + d := by
  have h1 := Nat.div_add_mod (x + (d - 1)) d
  rw [Nat.mul_comm]; omega

/-- Adding a multiple of the divisor adds to the ceiling. -/
theorem ceil_add_mul {x y d : Nat} (hd : 0 < d) : (x + y * d + (d - 1)) / d = (x + (d - 1)) / d + y := by
  rw [show x + y * d + (d - 1) = x + (d - 1) + y * d by omega, Nat.add_mul_div_right _ _ hd]

theorem debtOf_mono {p p' f f' : Nat} (hp : p ≤ p') (hf : f ≤ f') : debtOf p f ≤ debtOf p' f' :=
  ceil_div_mono (Nat.mul_le_mul hp hf)

/-- Growing the factor by `g ≥ FIXED_POINT_SCALE`, rounded up, never lowers it. -/
theorem le_grow {f g : Nat} (hg : fixedPointScale ≤ g) :
    f ≤ (f * g + (fixedPointScale - 1)) / fixedPointScale := by
  rw [Nat.le_div_iff_mul_le fixedPointScale_pos]
  have := Nat.mul_le_mul_left f hg
  omega

/-- A ceiling of `x * rf / 10_000` is at most `x` when `rf ≤ 10_000`. -/
theorem fee_le {x rf : Nat} (h : rf ≤ bpsDenominator) :
    (x * rf + (bpsDenominator - 1)) / bpsDenominator ≤ x := by
  have := Nat.mul_le_mul_left x h
  have h2 : (x * rf + (bpsDenominator - 1)) / bpsDenominator < x + 1 := by
    rw [Nat.div_lt_iff_lt_mul bpsDenominator_pos]
    simp only [bpsDenominator] at this ⊢
    omega
  omega

/-- A borrow of `a` adds `ceil(a * SCALE / f)` to the principal, which adds at least `a` to the
debt. -/
theorem debtOf_borrow {p a f : Nat} (hf : 0 < f) :
    debtOf p f + a ≤ debtOf (p + (a * fixedPointScale + (f - 1)) / f) f := by
  have h1 := le_ceil_mul (x := a * fixedPointScale) hf
  have h2 : p * f + a * fixedPointScale ≤ (p + (a * fixedPointScale + (f - 1)) / f) * f := by
    rw [Nat.add_mul]; omega
  unfold debtOf
  rw [← ceil_add_mul fixedPointScale_pos]
  exact ceil_div_mono h2

/-- Removing principal `r` worth at most `rp` (`r * f ≤ rp * SCALE`) lowers the debt by at most
`rp`. -/
theorem debtOf_repay {p r rp f : Nat} (hr : r * f ≤ rp * fixedPointScale) (hle : r ≤ p) :
    debtOf p f ≤ debtOf (p - r) f + rp := by
  have h1 : p * f = (p - r) * f + r * f := by
    rw [← Nat.add_mul, Nat.sub_add_cancel hle]
  unfold debtOf
  rw [← ceil_add_mul fixedPointScale_pos]
  exact ceil_div_mono (by omega)

/-- `floor(rp * SCALE / f)`, times `f`, is at most `rp * SCALE`. -/
theorem scaled_mul_le {rp f : Nat} : rp * fixedPointScale / f * f ≤ rp * fixedPointScale :=
  Nat.div_mul_le_self _ _

/-- Redeeming `sh` of `ts` shares pays at most the pool. -/
theorem redeem_le {sh tl ts : Nat} (h : sh ≤ ts) : sh * tl / ts ≤ tl :=
  Nat.div_le_of_le_mul (Nat.mul_le_mul_right tl h)

end Lending
