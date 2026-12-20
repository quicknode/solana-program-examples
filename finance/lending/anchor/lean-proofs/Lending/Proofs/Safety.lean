import Lending.Proofs.Conservation

/-!
# Reserve and obligation guarantees over every run

These follow from `Inv` (`reachable_inv`) and from what each step does to a reserve:

* `reachable_vault_backed`: a reserve's liquidity vault holds at least `available_liquidity`.
* `reachable_fees_le`: `accumulated_program_fees` is at most the reserve's gross liquidity.
* `reachable_factor_ge`, `reachable_factor_mono`: `borrow_accumulation_factor` is at least
  `FIXED_POINT_SCALE` and never decreases; `accrueInterest_debt_mono`: accrual never lowers
  `current_borrowed_amount`.
* `accrueInterest_fee_le`: the fee one accrual adds is at most the interest it adds.
* `collectProgramFees_pays`: `collect_program_fees` pays at most `accumulated_program_fees` and
  at most `available_liquidity`, and leaves the share supply and the principal alone.
* `reachable_collateral_backed`: each obligation's `deposited_shares` sit in its collateral vault.
-/

namespace Lending

/-- **(b) The liquidity vault backs `available_liquidity`** in every reachable state. -/
theorem reachable_vault_backed {W : Nat} {s₀ s : State} (h₀ : Init W s₀) (h : Reachable W s₀ s)
    {r : ReserveId} {res : Reserve} (hr : s.reserve r = some res) :
    res.availableLiquidity ≤ res.vault :=
  ((reachable_inv h₀ h).reserves r res hr).backed

/-- **(c) `accumulated_program_fees <= gross_liquidity`** in every reachable state, where gross
liquidity is `available_liquidity` plus the current borrowed amount (principal times factor,
rounded up). -/
theorem reachable_fees_le {W : Nat} {s₀ s : State} (h₀ : Init W s₀) (h : Reachable W s₀ s)
    {r : ReserveId} {res : Reserve} (hr : s.reserve r = some res) :
    res.accumulatedProgramFees ≤
      res.availableLiquidity + debtOf res.borrowedPrincipal res.borrowAccumulationFactor :=
  ((reachable_inv h₀ h).reserves r res hr).feesLe

/-- **(d) `borrow_accumulation_factor >= FIXED_POINT_SCALE`** in every reachable state. -/
theorem reachable_factor_ge {W : Nat} {s₀ s : State} (h₀ : Init W s₀) (h : Reachable W s₀ s)
    {r : ReserveId} {res : Reserve} (hr : s.reserve r = some res) :
    fixedPointScale ≤ res.borrowAccumulationFactor :=
  ((reachable_inv h₀ h).reserves r res hr).factorGe

theorem Reachable.trans {W : Nat} {s₀ s s' : State} (h : Reachable W s₀ s)
    (h' : Reachable W s s') : Reachable W s₀ s' := by
  induction h' with
  | init => exact h
  | step _ hs ih => exact .step ih hs

/-- Every reserve of `R` is still in `R'`, with an accumulation factor at least as large. -/
def Grows (R R' : ReserveId → Option Reserve) : Prop :=
  ∀ r res, R r = some res → ∃ res', R' r = some res' ∧
    res.borrowAccumulationFactor ≤ res'.borrowAccumulationFactor

theorem Grows.refl (R : ReserveId → Option Reserve) : Grows R R :=
  fun _ res h => ⟨res, h, Nat.le_refl _⟩

theorem Grows.trans {R R' R'' : ReserveId → Option Reserve} (h1 : Grows R R') (h2 : Grows R' R'') :
    Grows R R'' := by
  intro r res h
  obtain ⟨res', h', le1⟩ := h1 r res h
  obtain ⟨res'', h'', le2⟩ := h2 r res' h'
  exact ⟨res'', h'', Nat.le_trans le1 le2⟩

theorem grows_set {R R' : ReserveId → Option Reserve} {r : ReserveId} {x : Reserve}
    (hR : R' = fun r' => if r' = r then some x else R r')
    (h : ∀ res, R r = some res → res.borrowAccumulationFactor ≤ x.borrowAccumulationFactor) :
    Grows R R' := by
  intro r' res hr'
  subst hR
  by_cases e : r' = r
  · subst e; exact ⟨x, by simp, h res hr'⟩
  · exact ⟨res, by simp [e, hr'], Nat.le_refl _⟩

/-- Unfolds a state's reserve table after setters. -/
macro "reserve_simp" : tactic =>
  `(tactic| (simp -failIfUnchanged only [setReserve_reserve, setAta_reserve, setObligation_reserve,
    setShareVault_reserve]; rfl))

/-- No step removes a reserve or lowers its accumulation factor. -/
theorem step_grows {W : Nat} {s s' : State} (hinv : Inv W s) (h : Step W s s') :
    Grows s.reserve s'.reserve := by
  cases h with
  | initializeReserve signer m r mint config hr h =>
    obtain ⟨-, hnone, -, rfl⟩ := initializeReserve_eq_ok h
    exact grows_set (by funext r'; reserve_simp) (fun res h => by simp [hnone] at h)
  | updateReserveConfig signer r config h =>
    obtain ⟨res, res', hr, -, -, ha, rfl⟩ := updateReserveConfig_eq_ok h
    have := (accrueInterest_inv (hinv.reserves r res hr) ha).2.1
    exact grows_set (by funext r'; reserve_simp) (fun res0 h0 => by rw [hr] at h0; cases h0; exact this)
  | collectProgramFees signer r dst h =>
    obtain ⟨res, b, hr, -, -, -, -, -, rfl⟩ := collectProgramFees_eq_ok h
    exact grows_set (by funext r'; reserve_simp)
      (fun res0 h0 => by rw [hr] at h0; cases h0; exact Nat.le_refl _)
  | refreshReserve r h =>
    obtain ⟨res, res', hr, ha, rfl⟩ := refreshReserve_eq_ok h
    have := (accrueInterest_inv (hinv.reserves r res hr) ha).2.1
    exact grows_set (by funext r'; reserve_simp) (fun res0 h0 => by rw [hr] at h0; cases h0; exact this)
  | depositReserveLiquidity signer r dst amount h =>
    obtain ⟨res, shares, b, c, hr, -, -, -, -, -, -, -, -, -, -, rfl⟩ :=
      depositReserveLiquidity_eq_ok h
    exact grows_set (by funext r'; reserve_simp)
      (fun res0 h0 => by rw [hr] at h0; cases h0; exact Nat.le_refl _)
  | redeemReserveCollateral signer r dst shares h =>
    obtain ⟨res, amount, b, c, hr, -, -, -, -, -, -, -, -, -, -, rfl⟩ :=
      redeemReserveCollateral_eq_ok h
    exact grows_set (by funext r'; reserve_simp)
      (fun res0 h0 => by rw [hr] at h0; cases h0; exact Nat.le_refl _)
  | borrowObligationLiquidity signer o r dst amount price h =>
    obtain ⟨ob, res, p, bv, sa, borrows, c, hob, -, hr, -, -, -, -, -, -, -, -, -, -, -, -, -,
      -, -, -, -, rfl⟩ := borrowObligationLiquidity_eq_ok h
    exact grows_set (by funext r'; reserve_simp)
      (fun res0 h0 => by rw [hr] at h0; cases h0; exact Nat.le_refl _)
  | repayObligationLiquidity signer o r amount h =>
    obtain ⟨ob, res, principal, debt, scaled, b, hob, hr, -, -, -, -, -, -, -, -, -, -, -, -,
      -, rfl⟩ := repayObligationLiquidity_eq_ok h
    exact grows_set (by funext r'; reserve_simp)
      (fun res0 h0 => by rw [hr] at h0; cases h0; exact Nat.le_refl _)
  | liquidateObligation signer o rr cr dst amount repayPrice collateralPrice h =>
    obtain ⟨ob, rres, cres, v, rp, cp, principal, deposited, m, seized, scaled, b, c, hob, hrr, -,
      -, -, -, -, -, -, -, -, -, -, -, -, -, -, -, -, -, -, -, -, -, -, -, -, -, -, -, rfl⟩ :=
      liquidateObligation_eq_ok h
    exact grows_set (by funext r'; reserve_simp)
      (fun res0 h0 => by rw [hrr] at h0; cases h0; exact Nat.le_refl _)
  | donateReserve src r amount h =>
    obtain ⟨res, b, hr, -, -, rfl⟩ := donateReserve_eq_ok h
    exact grows_set (by funext r'; reserve_simp)
      (fun res0 h0 => by rw [hr] at h0; cases h0; exact Nat.le_refl _)
  | initializeLendingMarket signer m h =>
    obtain ⟨-, rfl⟩ := initializeLendingMarket_eq_ok h; exact Grows.refl _
  | setPrice signer m mint mantissa exponent confidence h =>
    rw [setPrice_eq_ok h]; exact Grows.refl _
  | initializeObligation signer m o ho h =>
    obtain ⟨-, rfl⟩ := initializeObligation_eq_ok h; exact Grows.refl _
  | refreshObligation o ob v hob => exact Grows.refl _
  | closeObligation signer o h =>
    obtain ⟨ob, -, -, -, -, rfl⟩ := closeObligation_eq_ok h; exact Grows.refl _
  | depositObligationCollateral signer o r amount h =>
    obtain ⟨ob, res, deposits, b, -, -, -, -, -, -, -, -, -, -, rfl⟩ :=
      depositObligationCollateral_eq_ok h
    exact Grows.refl _
  | withdrawObligationCollateral signer o r dst amount price h =>
    obtain ⟨ob, res, v, d, c, -, -, -, -, -, -, -, -, -, -, -, -, -, rfl⟩ :=
      withdrawObligationCollateral_eq_ok h
    exact Grows.refl _
  | transfer src dst t amount h =>
    obtain ⟨-, b, c, -, -, -, -, -, rfl⟩ := transfer_eq_ok h; exact Grows.refl _
  | donateShareVault src o r amount h =>
    obtain ⟨v, b, -, -, -, rfl⟩ := donateShareVault_eq_ok h; exact Grows.refl _
  | createAta w t hw h =>
    obtain ⟨-, rfl⟩ := createAta_eq_ok h; exact Grows.refl _
  | closeAta w t h =>
    obtain ⟨-, rfl⟩ := closeAta_eq_ok h; exact Grows.refl _
  | tick slot now hs => exact Grows.refl _

/-- **(d) `borrow_accumulation_factor` never decreases**: once a reserve exists, every later state
of the run still has it, with an accumulation factor at least as large. -/
theorem reachable_factor_mono {W : Nat} {s₀ s s' : State} (h₀ : Init W s₀) (h : Reachable W s₀ s)
    (h' : Reachable W s s') : Grows s.reserve s'.reserve := by
  induction h' with
  | init => exact Grows.refl _
  | step hr hs ih => exact ih.trans (step_grows (reachable_inv h₀ (h.trans hr)) hs)

/-- **(d) Accrual never lowers `current_borrowed_amount`.** -/
theorem accrueInterest_debt_mono {res res' : Reserve} {slot now : Nat}
    (h : res.accrueInterest slot now = .ok res') :
    debtOf res.borrowedPrincipal res.borrowAccumulationFactor ≤
      debtOf res'.borrowedPrincipal res'.borrowAccumulationFactor := by
  obtain ⟨f, fee, rfl, hc⟩ := accrueInterest_eq_ok h
  rcases hc with ⟨rfl, rfl⟩ | ⟨g, hg, rfl, rfl⟩
  · exact Nat.le_refl _
  · exact debtOf_mono (Nat.le_refl _) (le_grow hg)

/-- **(e) The fee from one accrual is at most the interest that accrual added**: the rise in
`accumulated_program_fees` is at most the rise in the current borrowed amount (given the reserve
factor is at most 100%, as `validate` makes sure). -/
theorem accrueInterest_fee_le {res res' : Reserve} {slot now : Nat}
    (hv : res.config.Valid) (h : res.accrueInterest slot now = .ok res') :
    res'.accumulatedProgramFees - res.accumulatedProgramFees ≤
      debtOf res'.borrowedPrincipal res'.borrowAccumulationFactor -
        debtOf res.borrowedPrincipal res.borrowAccumulationFactor := by
  obtain ⟨f, fee, rfl, hc⟩ := accrueInterest_eq_ok h
  rcases hc with ⟨rfl, rfl⟩ | ⟨g, hg, rfl, rfl⟩
  · simp
  · have := fee_le (x := debtOf res.borrowedPrincipal
        ((res.borrowAccumulationFactor * g + (fixedPointScale - 1)) / fixedPointScale) -
      debtOf res.borrowedPrincipal res.borrowAccumulationFactor) hv.reserveFactor_le
    simp only
    omega

/-- **(f) `collect_program_fees` pays out at most what it may**: the amount it moves to the
destination is at most `accumulated_program_fees` and at most `available_liquidity`, both drop by
exactly that amount, and the share supply and borrowed principal stay as they were. -/
theorem collectProgramFees_pays {s s' : State} {signer : Wallet} {r : ReserveId} {dst : Wallet}
    (h : collectProgramFees s signer r dst = .ok s') :
    ∃ res res' paid, s.reserve r = some res ∧ s'.reserve r = some res' ∧
      0 < paid ∧ paid ≤ res.accumulatedProgramFees ∧ paid ≤ res.availableLiquidity ∧
      res'.accumulatedProgramFees = res.accumulatedProgramFees - paid ∧
      res'.availableLiquidity = res.availableLiquidity - paid ∧
      res'.vault = res.vault - paid ∧
      res'.shareMintSupply = res.shareMintSupply ∧
      res'.borrowedPrincipal = res.borrowedPrincipal ∧
      res'.borrowAccumulationFactor = res.borrowAccumulationFactor ∧
      (s'.ata dst res.liquidityMint).getD 0 = (s.ata dst res.liquidityMint).getD 0 + paid := by
  obtain ⟨res, b, hr, -, hpos, -, hb, -, rfl⟩ := collectProgramFees_eq_ok h
  exact ⟨res, _, _, hr, ite_eq_left rfl, hpos, Nat.min_le_left _ _, Nat.min_le_right _ _, rfl, rfl, rfl,
    rfl, rfl, rfl, by simp [hb, setAta_ata]⟩

/-- **(g) Collateral is backed**: in every reachable state, each obligation's `deposited_shares`
for a reserve sit in that obligation's collateral vault for the reserve. -/
theorem reachable_collateral_backed {W : Nat} {s₀ s : State} (h₀ : Init W s₀)
    (h : Reachable W s₀ s) {o : ObligationId} {ob : Obligation} (hob : s.obligation o = some ob)
    {r : ReserveId} {d : Nat} (hd : lookup ob.deposits r = some d) :
    ∃ v, s.shareVault o r = some v ∧ d ≤ v :=
  ((reachable_inv h₀ h).obligations o ob hob).backed r d hd

end Lending
