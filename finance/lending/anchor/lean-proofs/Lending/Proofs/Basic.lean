import Lending.Model

/-!
# Unfolding the checks

Lemmas that turn a successful `Except` computation into the facts it checked: `bind_eq_ok`
splits a `do` block, and one lemma per helper (`require`, `checkU64`, `mulDivCeil`, ...) says
what its success means. Then the setters' `simp` lemmas, the token program's `debit` and
`credit`, and the obligation entry lists.
-/

namespace Lending

/-! ## `Except` -/

@[simp] theorem bind_eq_ok {α β : Type} {x : Except Failure α} {f : α → Except Failure β} {b : β} :
    (x >>= f) = .ok b ↔ ∃ a, x = .ok a ∧ f a = .ok b := by
  cases x <;> simp [bind, Except.bind]

@[simp] theorem pure_eq_ok {α : Type} {a b : α} : (pure a : Except Failure α) = .ok b ↔ a = b := by
  simp [pure, Except.pure]

@[simp] theorem error_eq_ok {α : Type} {e : Failure} {b : α} :
    (Except.error e : Except Failure α) = .ok b ↔ False := by simp

@[simp] theorem require_eq_ok {c : Prop} [Decidable c] {e : Failure} {u : Unit} :
    require c e = .ok u ↔ c := by
  unfold require; split <;> simp_all

@[simp] theorem getSome_eq_ok {α : Type} {o : Option α} {e : Failure} {a : α} :
    getSome o e = .ok a ↔ o = some a := by
  unfold getSome; split <;> simp_all

@[simp] theorem checkU64_eq_ok {x y : Nat} : checkU64 x = .ok y ↔ x < u64Limit ∧ x = y := by
  unfold checkU64; split <;> rename_i h <;> simp [h] <;> omega

@[simp] theorem checkU128_eq_ok {x y : Nat} : checkU128 x = .ok y ↔ x < u128Limit ∧ x = y := by
  unfold checkU128; split <;> rename_i h <;> simp [h] <;> omega

@[simp] theorem checkedSub_eq_ok {a b y : Nat} : checkedSub a b = .ok y ↔ b ≤ a ∧ a - b = y := by
  unfold checkedSub; split <;> rename_i h <;> simp [h] <;> omega

@[simp] theorem tenPow_eq_ok {e y : Nat} : tenPow e = .ok y ↔ 10 ^ e < u128Limit ∧ 10 ^ e = y := by
  simp [tenPow]

theorem mulDivFloor_eq_ok {a b d y : Nat} :
    mulDivFloor a b d = .ok y ↔ 0 < d ∧ a * b < u128Limit ∧ y = a * b / d := by
  simp only [mulDivFloor, bind_eq_ok, require_eq_ok, checkU128_eq_ok, pure_eq_ok]
  constructor
  · rintro ⟨_, h0, p, ⟨hp, rfl⟩, rfl⟩; exact ⟨h0, hp, rfl⟩
  · rintro ⟨h0, hp, rfl⟩; exact ⟨(), h0, _, ⟨hp, rfl⟩, rfl⟩

theorem mulDivCeil_eq_ok {a b d y : Nat} :
    mulDivCeil a b d = .ok y ↔
      0 < d ∧ a * b < u128Limit ∧ a * b + (d - 1) < u128Limit ∧ y = (a * b + (d - 1)) / d := by
  simp only [mulDivCeil, bind_eq_ok, require_eq_ok, checkU128_eq_ok, pure_eq_ok]
  constructor
  · rintro ⟨_, h0, p, ⟨hp, rfl⟩, q, ⟨hq, rfl⟩, rfl⟩; exact ⟨h0, hp, hq, rfl⟩
  · rintro ⟨h0, hp, hq, rfl⟩; exact ⟨(), h0, _, ⟨hp, rfl⟩, _, ⟨hq, rfl⟩, rfl⟩

theorem mulDiv_down_eq_ok {a b d y : Nat} :
    mulDiv a b d .down = .ok y ↔ 0 < d ∧ a * b < u128Limit ∧ y = a * b / d :=
  mulDivFloor_eq_ok

theorem mulDiv_up_eq_ok {a b d y : Nat} :
    mulDiv a b d .up = .ok y ↔
      0 < d ∧ a * b < u128Limit ∧ a * b + (d - 1) < u128Limit ∧ y = (a * b + (d - 1)) / d :=
  mulDivCeil_eq_ok

theorem marketValue_down_eq_ok {amount decimals price y : Nat} :
    marketValue amount decimals price .down = .ok y ↔
      10 ^ decimals < u128Limit ∧ amount * price < u128Limit ∧
        y = amount * price / 10 ^ decimals := by
  simp only [marketValue, bind_eq_ok, tenPow_eq_ok, mulDiv_down_eq_ok]
  constructor
  · rintro ⟨_, ⟨h1, rfl⟩, -, h2, rfl⟩; exact ⟨h1, h2, rfl⟩
  · rintro ⟨h1, h2, rfl⟩; exact ⟨_, ⟨h1, rfl⟩, Nat.pow_pos (by decide), h2, rfl⟩

theorem marketValue_up_eq_ok {amount decimals price y : Nat} :
    marketValue amount decimals price .up = .ok y ↔
      10 ^ decimals < u128Limit ∧ amount * price < u128Limit ∧
        amount * price + (10 ^ decimals - 1) < u128Limit ∧
        y = (amount * price + (10 ^ decimals - 1)) / 10 ^ decimals := by
  simp only [marketValue, bind_eq_ok, tenPow_eq_ok, mulDiv_up_eq_ok]
  constructor
  · rintro ⟨_, ⟨h1, rfl⟩, -, h2, h3, rfl⟩; exact ⟨h1, h2, h3, rfl⟩
  · rintro ⟨h1, h2, h3, rfl⟩; exact ⟨_, ⟨h1, rfl⟩, Nat.pow_pos (by decide), h2, h3, rfl⟩

theorem valueToAmount_down_eq_ok {value decimals price y : Nat} :
    valueToAmount value decimals price .down = .ok y ↔
      10 ^ decimals < u128Limit ∧ 0 < price ∧ value * 10 ^ decimals < u128Limit ∧
        value * 10 ^ decimals / price < u64Limit ∧ y = value * 10 ^ decimals / price := by
  simp only [valueToAmount, bind_eq_ok, tenPow_eq_ok, mulDiv_down_eq_ok, checkU64_eq_ok]
  constructor
  · rintro ⟨_, ⟨h1, rfl⟩, _, ⟨h2, h3, rfl⟩, h4, rfl⟩; exact ⟨h1, h2, h3, h4, rfl⟩
  · rintro ⟨h1, h2, h3, h4, rfl⟩; exact ⟨_, ⟨h1, rfl⟩, _, ⟨h2, h3, rfl⟩, h4, rfl⟩

/-! ## The reserve's quantities -/

theorem currentBorrowedAmount_eq_ok {r : Reserve} {y : Nat} :
    r.currentBorrowedAmount = .ok y ↔
      r.borrowedPrincipal * r.borrowAccumulationFactor < u128Limit ∧
        r.borrowedPrincipal * r.borrowAccumulationFactor + (fixedPointScale - 1) < u128Limit ∧
        debtOf r.borrowedPrincipal r.borrowAccumulationFactor < u64Limit ∧
        y = debtOf r.borrowedPrincipal r.borrowAccumulationFactor := by
  simp only [Reserve.currentBorrowedAmount, bind_eq_ok, mulDivCeil_eq_ok, checkU64_eq_ok, debtOf]
  constructor
  · rintro ⟨_, ⟨-, h1, h2, rfl⟩, h3, rfl⟩; exact ⟨h1, h2, h3, rfl⟩
  · rintro ⟨h1, h2, h3, rfl⟩; exact ⟨_, ⟨by decide, h1, h2, rfl⟩, h3, rfl⟩

theorem grossLiquidity_eq_ok {r : Reserve} {y : Nat} (h : r.grossLiquidity = .ok y) :
    y = r.availableLiquidity + debtOf r.borrowedPrincipal r.borrowAccumulationFactor := by
  simp only [Reserve.grossLiquidity, bind_eq_ok, pure_eq_ok] at h
  obtain ⟨c, hc, rfl⟩ := h
  rw [(currentBorrowedAmount_eq_ok.mp hc).2.2.2]

theorem totalLiquidity_eq_ok {r : Reserve} {y : Nat} (h : r.totalLiquidity = .ok y) :
    r.accumulatedProgramFees ≤ r.availableLiquidity + debtOf r.borrowedPrincipal r.borrowAccumulationFactor ∧
      y = r.availableLiquidity + debtOf r.borrowedPrincipal r.borrowAccumulationFactor -
        r.accumulatedProgramFees := by
  simp only [Reserve.totalLiquidity, bind_eq_ok, checkedSub_eq_ok] at h
  obtain ⟨g, hg, h1, rfl⟩ := h
  rw [grossLiquidity_eq_ok hg] at h1 ⊢
  exact ⟨h1, rfl⟩

/-! ## Setters -/

section setters
variable (s : State)

@[simp] theorem setAta_ata (w : Wallet) (t : Token) (v : Option Nat) (w' : Wallet) (t' : Token) :
    (setAta s w t v).ata w' t' = if w' = w ∧ t' = t then v else s.ata w' t' := rfl
@[simp] theorem setAta_market (w t v) : (setAta s w t v).market = s.market := rfl
@[simp] theorem setAta_reserve (w t v) : (setAta s w t v).reserve = s.reserve := rfl
@[simp] theorem setAta_obligation (w t v) : (setAta s w t v).obligation = s.obligation := rfl
@[simp] theorem setAta_shareVault (w t v) : (setAta s w t v).shareVault = s.shareVault := rfl
@[simp] theorem setAta_priceFeed (w t v) : (setAta s w t v).priceFeed = s.priceFeed := rfl
@[simp] theorem setAta_slot (w t v) : (setAta s w t v).slot = s.slot := rfl
@[simp] theorem setAta_now (w t v) : (setAta s w t v).now = s.now := rfl

@[simp] theorem setMarket_market (m v) (m' : MarketId) :
    (setMarket s m v).market m' = if m' = m then v else s.market m' := rfl
@[simp] theorem setMarket_ata (m v) : (setMarket s m v).ata = s.ata := rfl
@[simp] theorem setMarket_reserve (m v) : (setMarket s m v).reserve = s.reserve := rfl
@[simp] theorem setMarket_obligation (m v) : (setMarket s m v).obligation = s.obligation := rfl
@[simp] theorem setMarket_shareVault (m v) : (setMarket s m v).shareVault = s.shareVault := rfl
@[simp] theorem setMarket_slot (m v) : (setMarket s m v).slot = s.slot := rfl

@[simp] theorem setReserve_reserve (r : ReserveId) (v : Option Reserve) (r' : ReserveId) :
    (setReserve s r v).reserve r' = if r' = r then v else s.reserve r' := rfl
@[simp] theorem setReserve_ata (r v) : (setReserve s r v).ata = s.ata := rfl
@[simp] theorem setReserve_market (r v) : (setReserve s r v).market = s.market := rfl
@[simp] theorem setReserve_obligation (r v) : (setReserve s r v).obligation = s.obligation := rfl
@[simp] theorem setReserve_shareVault (r v) : (setReserve s r v).shareVault = s.shareVault := rfl
@[simp] theorem setReserve_priceFeed (r v) : (setReserve s r v).priceFeed = s.priceFeed := rfl
@[simp] theorem setReserve_slot (r v) : (setReserve s r v).slot = s.slot := rfl
@[simp] theorem setReserve_now (r v) : (setReserve s r v).now = s.now := rfl

@[simp] theorem setObligation_obligation (o : ObligationId) (v : Option Obligation)
    (o' : ObligationId) : (setObligation s o v).obligation o' = if o' = o then v else s.obligation o' :=
  rfl
@[simp] theorem setObligation_ata (o v) : (setObligation s o v).ata = s.ata := rfl
@[simp] theorem setObligation_market (o v) : (setObligation s o v).market = s.market := rfl
@[simp] theorem setObligation_reserve (o v) : (setObligation s o v).reserve = s.reserve := rfl
@[simp] theorem setObligation_shareVault (o v) : (setObligation s o v).shareVault = s.shareVault := rfl
@[simp] theorem setObligation_slot (o v) : (setObligation s o v).slot = s.slot := rfl

@[simp] theorem setShareVault_shareVault (o : ObligationId) (r : ReserveId) (v : Option Nat)
    (o' : ObligationId) (r' : ReserveId) :
    (setShareVault s o r v).shareVault o' r' = if o' = o ∧ r' = r then v else s.shareVault o' r' := rfl
@[simp] theorem setShareVault_ata (o r v) : (setShareVault s o r v).ata = s.ata := rfl
@[simp] theorem setShareVault_market (o r v) : (setShareVault s o r v).market = s.market := rfl
@[simp] theorem setShareVault_reserve (o r v) : (setShareVault s o r v).reserve = s.reserve := rfl
@[simp] theorem setShareVault_obligation (o r v) :
    (setShareVault s o r v).obligation = s.obligation := rfl
@[simp] theorem setShareVault_slot (o r v) : (setShareVault s o r v).slot = s.slot := rfl

@[simp] theorem setPriceFeed_ata (m t v) : (setPriceFeed s m t v).ata = s.ata := rfl
@[simp] theorem setPriceFeed_market (m t v) : (setPriceFeed s m t v).market = s.market := rfl
@[simp] theorem setPriceFeed_reserve (m t v) : (setPriceFeed s m t v).reserve = s.reserve := rfl
@[simp] theorem setPriceFeed_obligation (m t v) :
    (setPriceFeed s m t v).obligation = s.obligation := rfl
@[simp] theorem setPriceFeed_shareVault (m t v) :
    (setPriceFeed s m t v).shareVault = s.shareVault := rfl

@[simp] theorem tick_ata (a b) : (tick s a b).ata = s.ata := rfl
@[simp] theorem tick_market (a b) : (tick s a b).market = s.market := rfl
@[simp] theorem tick_reserve (a b) : (tick s a b).reserve = s.reserve := rfl
@[simp] theorem tick_obligation (a b) : (tick s a b).obligation = s.obligation := rfl
@[simp] theorem tick_shareVault (a b) : (tick s a b).shareVault = s.shareVault := rfl

end setters

theorem debit_eq_ok {s s' : State} {w : Wallet} {t : Token} {a : Nat} :
    debit s w t a = .ok s' ↔ ∃ b, s.ata w t = some b ∧ a ≤ b ∧ s' = setAta s w t (some (b - a)) := by
  unfold debit
  cases h : s.ata w t with
  | none => simp
  | some b =>
    by_cases ha : a ≤ b
    · simp [ha, eq_comm]
    · simp only [ha, ite_false, reduceCtorEq, Option.some.injEq, false_iff, not_exists, not_and]
      intro _ e; omega

theorem credit_eq_ok {s s' : State} {w : Wallet} {t : Token} {a : Nat} :
    credit s w t a = .ok s' ↔
      ∃ b, s.ata w t = some b ∧ b + a < u64Limit ∧ s' = setAta s w t (some (b + a)) := by
  unfold credit
  cases h : s.ata w t with
  | none => simp
  | some b =>
    by_cases ha : b + a < u64Limit
    · simp [ha, eq_comm]
    · simp only [ha, ite_false, reduceCtorEq, Option.some.injEq, false_iff, not_exists, not_and]
      intro _ e; subst e; omega

/-! ## Obligation entries -/

/-- No reserve appears twice in an entry list, as `upsert_*` ensures. -/
def Keyed : List (ReserveId × Nat) → Prop
  | [] => True
  | (k, _) :: t => lookup t k = none ∧ Keyed t

@[simp] theorem lookup_nil (r : ReserveId) : lookup [] r = none := rfl

theorem lookup_cons (k v t r) :
    lookup ((k, v) :: t) r = if k = r then some v else lookup t r := rfl

theorem lookup_setEntry (l : List (ReserveId × Nat)) (r x r') :
    lookup (setEntry l r x) r' = if r' = r ∧ (lookup l r).isSome then some x else lookup l r' := by
  induction l with
  | nil => simp [setEntry]
  | cons p t ih =>
    obtain ⟨k, v⟩ := p
    simp only [setEntry]
    by_cases hk : k = r
    · subst hk
      by_cases hr : k = r'
      · subst hr; simp [lookup_cons]
      · simp [lookup_cons, hr, Ne.symm hr]
    · simp only [hk, ite_false, lookup_cons, ih]
      by_cases hr : k = r'
      · subst hr; simp [hk]
      · simp [hr]

theorem lookup_eraseEntry_ne (l : List (ReserveId × Nat)) {r r'} (h : r' ≠ r) :
    lookup (eraseEntry l r) r' = lookup l r' := by
  induction l with
  | nil => rfl
  | cons p t ih =>
    obtain ⟨k, v⟩ := p
    simp only [eraseEntry]
    by_cases hk : k = r
    · subst hk; simp [lookup_cons, Ne.symm h]
    · simp only [hk, ite_false, lookup_cons, ih]

theorem eraseEntry_of_lookup_none (l : List (ReserveId × Nat)) {r} (h : lookup l r = none) :
    eraseEntry l r = l := by
  induction l with
  | nil => rfl
  | cons p t ih =>
    obtain ⟨k, v⟩ := p
    simp only [lookup_cons] at h
    by_cases hk : k = r
    · simp [hk] at h
    · simp only [hk, ite_false] at h
      simp only [eraseEntry, hk, ite_false, ih h]

theorem lookup_eraseEntry_self {l : List (ReserveId × Nat)} (hl : Keyed l) (r) :
    lookup (eraseEntry l r) r = none := by
  induction l with
  | nil => rfl
  | cons p t ih =>
    obtain ⟨k, v⟩ := p
    obtain ⟨h1, h2⟩ := hl
    simp only [eraseEntry]
    by_cases hk : k = r
    · subst hk; simp [h1]
    · simp [hk, lookup_cons, ih h2]

theorem lookup_append (l m : List (ReserveId × Nat)) (r) :
    lookup (l ++ m) r = (lookup l r).or (lookup m r) := by
  induction l with
  | nil => simp
  | cons p t ih =>
    obtain ⟨k, v⟩ := p
    simp only [List.cons_append, lookup_cons, ih]
    split <;> simp

theorem keyed_setEntry {l : List (ReserveId × Nat)} (hl : Keyed l) (r x) : Keyed (setEntry l r x) := by
  induction l with
  | nil => trivial
  | cons p t ih =>
    obtain ⟨k, v⟩ := p
    obtain ⟨h1, h2⟩ := hl
    simp only [setEntry]
    split
    · exact ⟨h1, h2⟩
    · rename_i hk
      refine ⟨?_, ih h2⟩
      rw [lookup_setEntry]
      simp [h1, hk]

theorem keyed_eraseEntry {l : List (ReserveId × Nat)} (hl : Keyed l) (r) : Keyed (eraseEntry l r) := by
  induction l with
  | nil => trivial
  | cons p t ih =>
    obtain ⟨k, v⟩ := p
    obtain ⟨h1, h2⟩ := hl
    simp only [eraseEntry]
    split
    · exact h2
    · rename_i hk
      refine ⟨?_, ih h2⟩
      rw [lookup_eraseEntry_ne _ hk]; exact h1

theorem keyed_append {l : List (ReserveId × Nat)} (hl : Keyed l) {r} (h : lookup l r = none) (x) :
    Keyed (l ++ [(r, x)]) := by
  induction l with
  | nil => exact ⟨rfl, trivial⟩
  | cons p t ih =>
    obtain ⟨k, v⟩ := p
    obtain ⟨h1, h2⟩ := hl
    simp only [lookup_cons] at h
    by_cases hk : k = r
    · simp [hk] at h
    · simp only [hk, ite_false] at h
      refine ⟨?_, ih h2 h⟩
      show lookup (t ++ [(r, x)]) k = none
      rw [lookup_append, h1]; simp [lookup_cons, Ne.symm hk]

theorem keyed_updateEntry {l : List (ReserveId × Nat)} (hl : Keyed l) (r x) :
    Keyed (updateEntry l r x) := by
  unfold updateEntry; split
  · exact keyed_eraseEntry hl r
  · exact keyed_setEntry hl r x

/-- After `updateEntry`, the entry for `r` holds `x`, or is gone when `x = 0`. -/
theorem lookup_updateEntry {l : List (ReserveId × Nat)} (hl : Keyed l) {r x} (hr : (lookup l r).isSome)
    (r') : lookup (updateEntry l r x) r' =
      if r' = r then (if x = 0 then none else some x) else lookup l r' := by
  unfold updateEntry
  by_cases hx : x = 0
  · simp only [hx, ite_true]
    by_cases h : r' = r
    · subst h; simp [lookup_eraseEntry_self hl]
    · simp [h, lookup_eraseEntry_ne _ h]
  · simp only [hx, ite_false, lookup_setEntry, hr, and_true]

theorem upsert_eq_ok {l l' : List (ReserveId × Nat)} {r} (h : upsert l r = .ok l') :
    (∀ r', lookup l' r' = if r' = r then some ((lookup l r).getD 0) else lookup l r') ∧
      (Keyed l → Keyed l') := by
  unfold upsert at h
  split at h
  · rename_i v hv
    cases h
    refine ⟨fun r' => ?_, id⟩
    by_cases h : r' = r
    · subst h; simp [hv]
    · simp [h]
  · rename_i hv
    split at h
    · cases h
      refine ⟨fun r' => ?_, fun hl => keyed_append hl hv 0⟩
      rw [lookup_append]
      by_cases h : r' = r
      · subst h; simp [hv, lookup_cons]
      · simp [h, lookup_cons, Ne.symm h]
    · cases h

end Lending
