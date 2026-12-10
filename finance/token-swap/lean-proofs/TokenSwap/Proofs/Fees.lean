import TokenSwap.Proofs.Basic

/-!
# The fee split

For any valid config and any `u64` input, `feeSplit` never fails, the fee never exceeds the input,
the admin's slice never exceeds the fee, and nothing is lost: `taxed_input + fee = input`.
The Kani harness checks the fee for inputs up to 4095; these hold for every `u64`.
-/

namespace TokenSwap

theorem divCeil_le {a b c : Nat} (hb : 0 < b) (h : a ≤ b * c) : divCeil a b ≤ c := by
  unfold divCeil
  apply Nat.le_of_lt_succ
  apply (Nat.div_lt_iff_lt_mul hb).2
  rw [Nat.succ_mul, Nat.mul_comm c b]
  omega

/-- `divCeil` really is the ceiling: `b · ⌈a / b⌉` covers `a`, by less than `b`. -/
theorem divCeil_spec {a b : Nat} (hb : 0 < b) :
    a ≤ b * divCeil a b ∧ b * divCeil a b < a + b := by
  unfold divCeil
  have h1 := Nat.div_add_mod (a + b - 1) b
  have h2 := Nat.mod_lt (a + b - 1) hb
  omega

theorem lt_u128_of_lt_u64 {a b : Nat} (ha : a < u64Limit) (hb : b ≤ BPS) : a * b < u128Limit := by
  have : a * b ≤ a * BPS := Nat.mul_le_mul_left a hb
  have : a * BPS < u64Limit * BPS := Nat.mul_lt_mul_of_pos_right ha (by decide)
  have : u64Limit * BPS < u128Limit := by decide
  omega

/-- The fee rounds up, so a trader can never trade fee-free by splitting a swap into dust. -/
def tradingFee (config : Config) (input : Nat) : Nat := divCeil (input * config.fee) BPS

/-- The admin's slice of a fee, also rounded up. -/
def adminPortion (config : Config) (fee : Nat) : Nat := divCeil (fee * config.adminShareBps) BPS

theorem tradingFee_le (config : Config) (hc : config.Valid) (input : Nat) :
    tradingFee config input ≤ input := by
  apply divCeil_le (by decide)
  rw [Nat.mul_comm BPS]
  exact Nat.mul_le_mul_left input (Nat.le_of_lt hc.1)

theorem adminPortion_le (config : Config) (hc : config.Valid) (fee : Nat) :
    adminPortion config fee ≤ fee := by
  apply divCeil_le (by decide)
  rw [Nat.mul_comm BPS]
  exact Nat.mul_le_mul_left fee (Nat.le_of_lt hc.2)

/-- For every valid config and every `u64` input, the fee arithmetic succeeds and returns exactly
the rounded-up fee, the rounded-up admin slice, and `input - fee`. -/
theorem feeSplit_eq (config : Config) (hc : config.Valid) (input : Nat) (hi : input < u64Limit) :
    feeSplit config input =
      .ok (tradingFee config input, adminPortion config (tradingFee config input),
        input - tradingFee config input) := by
  have hf := tradingFee_le config hc input
  have ha := adminPortion_le config hc (tradingFee config input)
  have m1 : input * config.fee < u128Limit := lt_u128_of_lt_u64 hi (Nat.le_of_lt hc.1)
  have m2 : tradingFee config input * config.adminShareBps < u128Limit :=
    lt_u128_of_lt_u64 (by omega) (Nat.le_of_lt hc.2)
  have t1 : tradingFee config input < u64Limit := by omega
  have t2 : adminPortion config (tradingFee config input) < u64Limit := by omega
  simp only [tradingFee, adminPortion] at m2 t1 t2 hf ⊢
  simp only [feeSplit, mul128_of_lt m1, ok_bind, mul128_of_lt m2, toU64_of_lt t1,
    toU64_of_lt t2, sub64_of_le hf]
  rfl

/-- Nothing is created or lost in the split. -/
theorem feeSplit_conserves (config : Config) (hc : config.Valid) (input : Nat) :
    (input - tradingFee config input) + tradingFee config input = input := by
  have := tradingFee_le config hc input
  omega

end TokenSwap
