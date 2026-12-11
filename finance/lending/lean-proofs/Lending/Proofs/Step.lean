import Lending.Proofs.Invariant

/-!
# Every step keeps `Inv`

`step_inv` takes each step in turn. The obligation cases share two lemmas about an entry list
and its collateral vaults: `put_backed` for posting collateral, `take_backed` for taking it out.
-/

namespace Lending

/-- Posting `a` shares of reserve `r`: the entry for `r` (created by `upsert` if needed) and its
vault both grow by `a`, so every entry stays backed and every vault owned. -/
theorem put_backed {l l' : List (ReserveId × Nat)} {r : ReserveId} {a : Nat}
    {V : ReserveId → Option Nat} (hup : upsert l r = .ok l')
    (hback : ∀ r' d, lookup l r' = some d → ∃ v, V r' = some v ∧ d ≤ v)
    (hown : ∀ r' x, V r' = some x → (lookup l r').isSome) :
    (∀ r' d, lookup (setEntry l' r ((lookup l' r).getD 0 + a)) r' = some d →
      ∃ v, (if r' = r then some ((V r).getD 0 + a) else V r') = some v ∧ d ≤ v) ∧
    (∀ r' x, (if r' = r then some ((V r).getD 0 + a) else V r') = some x →
      (lookup (setEntry l' r ((lookup l' r).getD 0 + a)) r').isSome) := by
  have hl := (upsert_eq_ok hup).1
  have hs : (lookup l' r).isSome := by simp [hl r]
  constructor
  · intro r' d h
    rw [lookup_setEntry] at h
    by_cases e : r' = r
    · subst e
      simp only [hs, and_self, ite_true, Option.some.injEq] at h
      subst h
      refine ⟨(V r').getD 0 + a, by simp, ?_⟩
      rw [hl r']; simp only [ite_true, Option.getD_some]
      cases hd : lookup l r' with
      | none => simp
      | some d0 =>
        obtain ⟨v, hv, hle⟩ := hback r' d0 hd
        simp [hv]; omega
    · simp only [e, false_and, ite_false, hl r'] at h ⊢
      exact hback r' d h
  · intro r' x h
    rw [lookup_setEntry]
    by_cases e : r' = r
    · subst e; simp [hs]
    · simp only [e, ite_false, false_and, hl r'] at h ⊢
      exact hown r' x h

/-- Taking `a ≤ d` shares out of the entry for `r`, whose vault holds `v`: the entry drops to
`d - a`, or goes when that is 0, and the vault drops by `a`, or closes. Every entry stays backed
and every vault owned. -/
theorem take_backed {l : List (ReserveId × Nat)} {r : ReserveId} {d v a : Nat}
    {V : ReserveId → Option Nat} (hk : Keyed l) (hd : lookup l r = some d) (hv : V r = some v)
    (hle : a ≤ d)
    (hback : ∀ r' d, lookup l r' = some d → ∃ v, V r' = some v ∧ d ≤ v)
    (hown : ∀ r' x, V r' = some x → (lookup l r').isSome) :
    (∀ r' d', lookup (updateEntry l r (d - a)) r' = some d' →
      ∃ x, (if r' = r then (if d - a = 0 then none else some (v - a)) else V r') = some x ∧ d' ≤ x) ∧
    (∀ r' x, (if r' = r then (if d - a = 0 then none else some (v - a)) else V r') = some x →
      (lookup (updateEntry l r (d - a)) r').isSome) := by
  have hs : (lookup l r).isSome := by simp [hd]
  obtain ⟨v', hv', hdv⟩ := hback r d hd
  rw [hv] at hv'; cases hv'
  constructor
  · intro r' d' h
    rw [lookup_updateEntry hk hs] at h
    by_cases e : r' = r
    · subst e
      by_cases hz : d - a = 0
      · simp [hz] at h
      · simp only [hz, ite_false, ite_true, Option.some.injEq] at h ⊢
        subst h; exact ⟨_, rfl, by omega⟩
    · simp only [e, ite_false] at h ⊢
      exact hback r' d' h
  · intro r' x h
    rw [lookup_updateEntry hk hs]
    by_cases e : r' = r
    · subst e
      by_cases hz : d - a = 0
      · simp [hz] at h
      · simp [hz]
    · simp only [e, ite_false] at h ⊢
      exact hown r' x h

theorem redeemAmount_le {res : Reserve} {shares amount : Nat}
    (h : res.redeemAmount shares = .ok amount) (hs : shares ≤ res.shareMintSupply) :
    amount + res.accumulatedProgramFees ≤
      res.availableLiquidity + debtOf res.borrowedPrincipal res.borrowAccumulationFactor := by
  unfold Reserve.redeemAmount at h
  simp only [bind_eq_ok, require_eq_ok, checkU64_eq_ok, mulDivFloor_eq_ok, exists_const] at h
  obtain ⟨-, total, ht, _, ⟨-, -, rfl⟩, -, rfl⟩ := h
  obtain ⟨h1, rfl⟩ := totalLiquidity_eq_ok ht
  have := redeem_le (tl := res.availableLiquidity +
    debtOf res.borrowedPrincipal res.borrowAccumulationFactor - res.accumulatedProgramFees)
    (show shares ≤ res.totalShares by unfold Reserve.totalShares; omega)
  omega

/-- **`Inv` survives every step.** -/
theorem step_inv {W : Nat} {s s' : State} (hinv : Inv W s) (h : Step W s s') : Inv W s' := by
  cases h with
  | initializeLendingMarket signer m h =>
    obtain ⟨-, rfl⟩ := initializeLendingMarket_eq_ok h
    exact hinv.frame hinv.ataRange rfl rfl rfl
  | initializeReserve signer m r mint config hr h =>
    obtain ⟨-, -, hv, rfl⟩ := initializeReserve_eq_ok h
    refine hinv.reserveStep hr hinv.ataRange rfl ⟨hv, Nat.le_refl _, Nat.le_refl _, Nat.zero_le _⟩
      rfl rfl
  | updateReserveConfig signer r config h =>
    obtain ⟨res, res', hr, hv, -, ha, rfl⟩ := updateReserveConfig_eq_ok h
    have hi := (accrueInterest_inv (hinv.reserves r res hr) ha).1
    exact hinv.reserveStep (hinv.reserveRange r res hr) hinv.ataRange rfl
      ⟨hv, hi.factorGe, hi.backed, hi.feesLe⟩ rfl rfl
  | setPrice signer m mint mantissa exponent confidence h =>
    rw [setPrice_eq_ok h]
    exact hinv.frame hinv.ataRange rfl rfl rfl
  | collectProgramFees signer r dst h =>
    obtain ⟨res, b, hr, -, -, -, hb, -, rfl⟩ := collectProgramFees_eq_ok h
    have hi := hinv.reserves r res hr
    have hb1 := hi.backed
    have hf := hi.feesLe
    refine hinv.reserveStep (hinv.reserveRange r res hr)
      (ataRange_setAta hinv.ataRange (hinv.ataRange _ _ _ hb)) rfl
      ⟨hi.configValid, hi.factorGe, by simp only; omega, by simp only; omega⟩ rfl rfl
  | refreshReserve r h =>
    obtain ⟨res, res', hr, ha, rfl⟩ := refreshReserve_eq_ok h
    exact hinv.reserveStep (hinv.reserveRange r res hr) hinv.ataRange rfl
      (accrueInterest_inv (hinv.reserves r res hr) ha).1 rfl rfl
  | depositReserveLiquidity signer r dst amount h =>
    obtain ⟨res, shares, b, c, hr, -, -, -, -, -, hb, -, -, hc, -, rfl⟩ :=
      depositReserveLiquidity_eq_ok h
    have hi := hinv.reserves r res hr
    have h1 := ataRange_setAta (t := res.liquidityMint) (v := some (b - amount)) hinv.ataRange
      (hinv.ataRange _ _ _ hb)
    have hb1 := hi.backed
    have hf := hi.feesLe
    exact hinv.reserveStep (hinv.reserveRange r res hr) (ataRange_setAta h1 (h1 _ _ _ hc)) rfl
      ⟨hi.configValid, hi.factorGe, by simp only; omega, by simp only; omega⟩ rfl rfl
  | redeemReserveCollateral signer r dst shares h =>
    obtain ⟨res, amount, b, c, hr, -, -, hra, hav, hsh, hb, -, -, hc, -, rfl⟩ :=
      redeemReserveCollateral_eq_ok h
    have hi := hinv.reserves r res hr
    have h1 := ataRange_setAta (t := .share r) (v := some (b - shares)) hinv.ataRange (hinv.ataRange _ _ _ hb)
    have hb1 := hi.backed
    have hf := redeemAmount_le hra hsh
    exact hinv.reserveStep (hinv.reserveRange r res hr) (ataRange_setAta h1 (h1 _ _ _ hc)) rfl
      ⟨hi.configValid, hi.factorGe, by simp only; omega, by simp only; omega⟩ rfl rfl
  | initializeObligation signer m o ho h =>
    obtain ⟨hnone, rfl⟩ := initializeObligation_eq_ok h
    refine hinv.obligationStep ho hinv.ataRange
      (fun r res h => ⟨hinv.reserveRange r res h, hinv.reserves r res h⟩) rfl (fun _ _ _ => rfl)
      ?_ ?_
    · intro ob e; cases e
      exact ⟨trivial, trivial, fun r d h => by simp at h⟩
    · intro r v h
      simp [hinv.noVault hnone r] at h
  | refreshObligation o ob v hob =>
    have hi := hinv.obligations o ob hob
    refine hinv.obligationStep (hinv.obligationRange o ob hob) hinv.ataRange
      (fun r res h => ⟨hinv.reserveRange r res h, hinv.reserves r res h⟩) rfl (fun _ _ _ => rfl)
      ?_ ?_
    · intro ob' e; cases e
      exact ⟨hi.depositsKeyed, hi.borrowsKeyed, hi.backed⟩
    · intro r x h
      obtain ⟨ob', hob', hl⟩ := hinv.vaultOwned o r x h
      rw [hob] at hob'; cases hob'
      exact ⟨_, rfl, hl⟩
  | closeObligation signer o h =>
    obtain ⟨ob, hob, -, hd, -, rfl⟩ := closeObligation_eq_ok h
    refine hinv.obligationStep (hinv.obligationRange o ob hob) hinv.ataRange
      (fun r res h => ⟨hinv.reserveRange r res h, hinv.reserves r res h⟩) rfl (fun _ _ _ => rfl)
      (fun _ e => by cases e) ?_
    intro r x h
    obtain ⟨ob', hob', hl⟩ := hinv.vaultOwned o r x h
    rw [hob] at hob'; cases hob'
    simp [hd] at hl
  | depositObligationCollateral signer o r amount h =>
    obtain ⟨ob, res, deposits, b, hob, -, hr, -, -, hup, -, hb, -, -, rfl⟩ :=
      depositObligationCollateral_eq_ok h
    have hi := hinv.obligations o ob hob
    have hput := put_backed (a := amount) (V := s.shareVault o) hup hi.backed
      (fun r' x hx => by
        obtain ⟨ob', hob', hl⟩ := hinv.vaultOwned o r' x hx
        rw [hob] at hob'; cases hob'; exact hl)
    refine hinv.obligationStep (hinv.obligationRange o ob hob)
      (ataRange_setAta hinv.ataRange (hinv.ataRange _ _ _ hb))
      (fun r res h => ⟨hinv.reserveRange r res h, hinv.reserves r res h⟩) rfl
      (fun o' r' e => by simp [e]) ?_ ?_
    · intro ob' e; cases e
      refine ⟨keyed_setEntry ((upsert_eq_ok hup).2 hi.depositsKeyed) _ _, hi.borrowsKeyed, ?_⟩
      intro r' d hd
      simpa using hput.1 r' d hd
    · intro r' x hx
      exact ⟨_, rfl, hput.2 r' x (by simpa using hx)⟩
  | withdrawObligationCollateral signer o r dst amount price h =>
    obtain ⟨ob, res, v, d, c, hob, -, hr, -, hv, -, hd, hle, -, -, hc, -, rfl⟩ :=
      withdrawObligationCollateral_eq_ok h
    have hi := hinv.obligations o ob hob
    have htake := take_backed (a := amount) hi.depositsKeyed hd hv hle hi.backed
      (fun r' x hx => by
        obtain ⟨ob', hob', hl⟩ := hinv.vaultOwned o r' x hx
        rw [hob] at hob'; cases hob'; exact hl)
    refine hinv.obligationStep (hinv.obligationRange o ob hob)
      (ataRange_setAta hinv.ataRange (hinv.ataRange _ _ _ hc))
      (fun r res h => ⟨hinv.reserveRange r res h, hinv.reserves r res h⟩) rfl
      (fun o' r' e => by simp [e]) ?_ ?_
    · intro ob' e; cases e
      refine ⟨keyed_updateEntry hi.depositsKeyed _ _, hi.borrowsKeyed, ?_⟩
      intro r' d' hd'
      simpa using htake.1 r' d' hd'
    · intro r' x hx
      exact ⟨_, rfl, htake.2 r' x (by simpa using hx)⟩
  | borrowObligationLiquidity signer o r dst amount price h =>
    obtain ⟨ob, res, p, bv, sa, borrows, c, hob, -, hr, -, -, -, -, -, -, -, -, -, hav, hsa, -, hbo,
      -, -, hc, -, rfl⟩ := borrowObligationLiquidity_eq_ok h
    have hi := hinv.obligations o ob hob
    have hri := hinv.reserves r res hr
    obtain ⟨-, -, -, rfl⟩ := mulDivCeil_eq_ok.mp hsa
    have hf0 : 0 < res.borrowAccumulationFactor := by
      have := hri.factorGe; have := fixedPointScale_pos; omega
    have hdb := debtOf_borrow (p := res.borrowedPrincipal) (a := amount) hf0
    have hb1 := hri.backed
    have hf := hri.feesLe
    refine hinv.obligationStep (hinv.obligationRange o ob hob)
      (ataRange_setAta hinv.ataRange (hinv.ataRange _ _ _ hc))
      (hinv.reserves_set (hinv.reserveRange r res hr)
        ⟨hri.configValid, hri.factorGe, by simp only; omega, by simp only; omega⟩) rfl
      (fun o' r' e => rfl) ?_ ?_
    · intro ob' e; cases e
      exact ⟨hi.depositsKeyed, keyed_setEntry ((upsert_eq_ok hbo).2 hi.borrowsKeyed) _ _, hi.backed⟩
    · intro r' x hx
      obtain ⟨ob', hob', hl⟩ := hinv.vaultOwned o r' x hx
      rw [hob] at hob'; cases hob'
      exact ⟨_, rfl, hl⟩
  | repayObligationLiquidity signer o r amount h =>
    obtain ⟨ob, res, principal, debt, scaled, b, hob, hr, -, -, -, hp, -, -, -, hsc, hle, -, hb, -,
      -, rfl⟩ := repayObligationLiquidity_eq_ok h
    have hi := hinv.obligations o ob hob
    have hri := hinv.reserves r res hr
    obtain ⟨-, -, rfl⟩ := mulDivFloor_eq_ok.mp hsc
    have hm : min (min amount debt * fixedPointScale / res.borrowAccumulationFactor) principal *
        res.borrowAccumulationFactor ≤ min amount debt * fixedPointScale :=
      Nat.le_trans (Nat.mul_le_mul_right _ (Nat.min_le_left _ _)) scaled_mul_le
    have hdr := debtOf_repay (f := res.borrowAccumulationFactor) hm hle
    have hb1 := hri.backed
    have hf := hri.feesLe
    refine hinv.obligationStep (hinv.obligationRange o ob hob)
      (ataRange_setAta hinv.ataRange (hinv.ataRange _ _ _ hb))
      (hinv.reserves_set (hinv.reserveRange r res hr)
        ⟨hri.configValid, hri.factorGe, by simp only; omega, by simp only; omega⟩) rfl
      (fun o' r' e => rfl) ?_ ?_
    · intro ob' e; cases e
      exact ⟨hi.depositsKeyed, keyed_updateEntry hi.borrowsKeyed _ _, hi.backed⟩
    · intro r' x hx
      obtain ⟨ob', hob', hl⟩ := hinv.vaultOwned o r' x hx
      rw [hob] at hob'; cases hob'
      exact ⟨_, rfl, hl⟩
  | liquidateObligation signer o rr cr dst amount repayPrice collateralPrice h =>
    obtain ⟨ob, rres, cres, v, rp, cp, principal, deposited, m, seized, scaled, b, c, hob, hrr, -,
      -, -, hv, -, -, -, -, -, -, -, -, -, hd, -, -, -, -, hsd, hsc, hle, -, hb, -, -, -, hc, -, rfl⟩ :=
      liquidateObligation_eq_ok h
    have hi := hinv.obligations o ob hob
    have hri := hinv.reserves rr rres hrr
    obtain ⟨-, -, rfl⟩ := mulDivFloor_eq_ok.mp hsc
    have hm : min (min amount m * fixedPointScale / rres.borrowAccumulationFactor) principal *
        rres.borrowAccumulationFactor ≤ min amount m * fixedPointScale :=
      Nat.le_trans (Nat.mul_le_mul_right _ (Nat.min_le_left _ _)) scaled_mul_le
    have hdr := debtOf_repay (f := rres.borrowAccumulationFactor) hm hle
    have hb1 := hri.backed
    have hf := hri.feesLe
    have htake := take_backed (a := seized) hi.depositsKeyed hd hv hsd hi.backed
      (fun r' x hx => by
        obtain ⟨ob', hob', hl⟩ := hinv.vaultOwned o r' x hx
        rw [hob] at hob'; cases hob'; exact hl)
    have h1 := ataRange_setAta (t := rres.liquidityMint) (v := some (b - min amount m)) hinv.ataRange (hinv.ataRange _ _ _ hb)
    refine hinv.obligationStep (hinv.obligationRange o ob hob) (ataRange_setAta h1 (h1 _ _ _ hc))
      (hinv.reserves_set (hinv.reserveRange rr rres hrr)
        ⟨hri.configValid, hri.factorGe, by simp only; omega, by simp only; omega⟩) rfl
      (fun o' r' e => by simp [e]) ?_ ?_
    · intro ob' e; cases e
      refine ⟨keyed_updateEntry hi.depositsKeyed _ _, keyed_updateEntry hi.borrowsKeyed _ _, ?_⟩
      intro r' d' hd'
      simpa using htake.1 r' d' hd'
    · intro r' x hx
      exact ⟨_, rfl, htake.2 r' x (by simpa using hx)⟩
  | transfer src dst t amount h =>
    obtain ⟨-, b, c, hb, -, hc, -, -, rfl⟩ := transfer_eq_ok h
    have h1 := ataRange_setAta (t := t) (v := some (b - amount)) hinv.ataRange
      (hinv.ataRange _ _ _ hb)
    exact hinv.frame (ataRange_setAta h1 (hinv.ataRange _ _ _ hc)) rfl rfl rfl
  | donateReserve src r amount h =>
    obtain ⟨res, b, hr, hb, -, rfl⟩ := donateReserve_eq_ok h
    have hi := hinv.reserves r res hr
    have hb1 := hi.backed
    exact hinv.reserveStep (hinv.reserveRange r res hr)
      (ataRange_setAta hinv.ataRange (hinv.ataRange _ _ _ hb)) rfl
      ⟨hi.configValid, hi.factorGe, by simp only; omega, hi.feesLe⟩ rfl rfl
  | donateShareVault src o r amount h =>
    obtain ⟨v, b, hv, hb, -, rfl⟩ := donateShareVault_eq_ok h
    obtain ⟨ob, hob, hl⟩ := hinv.vaultOwned o r v hv
    have hi := hinv.obligations o ob hob
    refine hinv.obligationStep (ob' := some ob) (hinv.obligationRange o ob hob)
      (ataRange_setAta hinv.ataRange (hinv.ataRange _ _ _ hb))
      (fun r res h => ⟨hinv.reserveRange r res h, hinv.reserves r res h⟩)
      (by funext o'; simp only [setShareVault_obligation, setAta_obligation,
        setObligation_obligation]; split <;> simp_all)
      (fun o' r' e => by simp [e]) ?_ ?_
    · intro ob' e; cases e
      refine ⟨hi.depositsKeyed, hi.borrowsKeyed, ?_⟩
      intro r' d hd
      obtain ⟨x, hx, hle⟩ := hi.backed r' d hd
      by_cases e : r' = r
      · subst e; rw [hv] at hx; cases hx
        exact ⟨v + amount, by simp, by omega⟩
      · exact ⟨x, by simp [e, hx], hle⟩
    · intro r' x hx
      by_cases e : r' = r
      · subst e; exact ⟨_, rfl, hl⟩
      · simp only [setShareVault_shareVault, setAta_shareVault, e, and_false, ite_false] at hx
        obtain ⟨ob', hob', hl'⟩ := hinv.vaultOwned o r' x hx
        rw [hob] at hob'; cases hob'
        exact ⟨_, rfl, hl'⟩
  | createAta w t hw h =>
    obtain ⟨-, rfl⟩ := createAta_eq_ok h
    exact hinv.frame (ataRange_setAta hinv.ataRange hw) rfl rfl rfl
  | closeAta w t h =>
    obtain ⟨-, rfl⟩ := closeAta_eq_ok h
    refine hinv.frame ?_ rfl rfl rfl
    intro w' t' b hb
    simp only [setAta_ata] at hb
    split at hb
    · cases hb
    · exact hinv.ataRange w' t' b hb
  | tick slot now hs => exact hinv.frame hinv.ataRange rfl rfl rfl

/-- **Every reachable state satisfies `Inv`.** -/
theorem reachable_inv {W : Nat} {s₀ s : State} (h₀ : Init W s₀) (h : Reachable W s₀ s) :
    Inv W s := by
  induction h with
  | init => exact h₀.inv
  | step _ hs ih => exact step_inv ih hs

end Lending
