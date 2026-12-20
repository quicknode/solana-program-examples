import Lending.Proofs.Arith

/-!
# What holds after every run

`Inv` is what holds in every reachable state:

* every reserve's config passes `ReserveConfig::validate`, its accumulation factor is at least
  `FIXED_POINT_SCALE`, its liquidity vault holds at least `available_liquidity`, and
  `accumulated_program_fees` is at most its gross liquidity (`ReserveInv`);
* no reserve appears twice in an obligation's entries, and each deposit entry's
  `deposited_shares` sit in that obligation's collateral vault for the reserve (`ObligationInv`);
* a collateral vault exists only for an entry of an existing obligation;
* accounts, reserves and obligations exist only below `W`.

`step_inv` shows every step keeps it, and `reachable_inv` that every run does.
-/

namespace Lending

/-- What holds for every reserve. -/
structure ReserveInv (res : Reserve) : Prop where
  /-- Its config passes `ReserveConfig::validate`. -/
  configValid : res.config.Valid
  /-- `borrow_accumulation_factor >= FIXED_POINT_SCALE`. -/
  factorGe : fixedPointScale ≤ res.borrowAccumulationFactor
  /-- The liquidity vault holds at least `available_liquidity`. -/
  backed : res.availableLiquidity ≤ res.vault
  /-- `accumulated_program_fees <= gross_liquidity`, so `total_liquidity` never underflows. -/
  feesLe : res.accumulatedProgramFees ≤
    res.availableLiquidity + debtOf res.borrowedPrincipal res.borrowAccumulationFactor

/-- What holds for the obligation `ob` at `o`. -/
structure ObligationInv (s : State) (o : ObligationId) (ob : Obligation) : Prop where
  depositsKeyed : Keyed ob.deposits
  borrowsKeyed : Keyed ob.borrows
  /-- Each deposit entry's `deposited_shares` sit in the obligation's collateral vault for that
  reserve. -/
  backed : ∀ r d, lookup ob.deposits r = some d → ∃ v, s.shareVault o r = some v ∧ d ≤ v

structure Inv (W : Nat) (s : State) : Prop where
  ataRange : ∀ w t b, s.ata w t = some b → w < W
  reserveRange : ∀ r res, s.reserve r = some res → r < W
  obligationRange : ∀ o ob, s.obligation o = some ob → o < W
  reserves : ∀ r res, s.reserve r = some res → ReserveInv res
  obligations : ∀ o ob, s.obligation o = some ob → ObligationInv s o ob
  /-- A collateral vault exists only for a deposit entry of an existing obligation. -/
  vaultOwned : ∀ o r v, s.shareVault o r = some v →
    ∃ ob, s.obligation o = some ob ∧ (lookup ob.deposits r).isSome

/-- A run starts with no reserves, obligations or collateral vaults, accounts only for the first
`W` wallets, and no share tokens. -/
structure Init (W : Nat) (s : State) : Prop where
  noReserves : ∀ r, s.reserve r = none
  noObligations : ∀ o, s.obligation o = none
  noVaults : ∀ o r, s.shareVault o r = none
  ataRange : ∀ w t b, s.ata w t = some b → w < W
  noShares : ∀ w r, (s.ata w (.share r)).getD 0 = 0

theorem Init.inv {W : Nat} {s : State} (h : Init W s) : Inv W s where
  ataRange := h.ataRange
  reserveRange r res hr := by simp [h.noReserves r] at hr
  obligationRange o ob ho := by simp [h.noObligations o] at ho
  reserves r res hr := by simp [h.noReserves r] at hr
  obligations o ob ho := by simp [h.noObligations o] at ho
  vaultOwned o r v hv := by simp [h.noVaults o r] at hv

/-! ## Reserves -/

theorem ReserveConfig.Valid.reserveFactor_le {c : ReserveConfig} (h : c.Valid) :
    c.reserveFactorBps ≤ bpsDenominator := h.1.2.2.2.2.1

/-- **Accrual keeps a reserve's invariant**, never lowers the accumulation factor, and changes
nothing but the factor, the fees and the two clocks. -/
theorem accrueInterest_inv {res res' : Reserve} {slot now : Nat} (hi : ReserveInv res)
    (h : res.accrueInterest slot now = .ok res') :
    ReserveInv res' ∧ res.borrowAccumulationFactor ≤ res'.borrowAccumulationFactor ∧
      res'.availableLiquidity = res.availableLiquidity ∧ res'.vault = res.vault ∧
      res'.shareMintSupply = res.shareMintSupply ∧
      res'.borrowedPrincipal = res.borrowedPrincipal ∧ res'.liquidityMint = res.liquidityMint ∧
      res'.config = res.config := by
  obtain ⟨f, fee, rfl, hc⟩ := accrueInterest_eq_ok h
  refine ⟨?_, ?_, rfl, rfl, rfl, rfl, rfl, rfl⟩
  · rcases hc with ⟨rfl, rfl⟩ | ⟨g, hg, rfl, rfl⟩
    · exact ⟨hi.configValid, hi.factorGe, hi.backed, by have := hi.feesLe; simp only; omega⟩
    · have h1 := le_grow (f := res.borrowAccumulationFactor) hg
      have h2 := debtOf_mono (p := res.borrowedPrincipal) (Nat.le_refl _) h1
      have h3 := fee_le (x := debtOf res.borrowedPrincipal
          ((res.borrowAccumulationFactor * g + (fixedPointScale - 1)) / fixedPointScale) -
        debtOf res.borrowedPrincipal res.borrowAccumulationFactor)
        hi.configValid.reserveFactor_le
      have h4 := hi.feesLe
      have h5 := hi.factorGe
      exact ⟨hi.configValid, by simp only; omega, hi.backed, by simp only; omega⟩
  · rcases hc with ⟨rfl, rfl⟩ | ⟨g, hg, rfl, rfl⟩
    · exact Nat.le_refl _
    · exact le_grow hg

/-! ## Frames -/

theorem ObligationInv.congr {s s' : State} {o : ObligationId} {ob : Obligation}
    (h : ObligationInv s o ob) (hv : ∀ r, s'.shareVault o r = s.shareVault o r) :
    ObligationInv s' o ob where
  depositsKeyed := h.depositsKeyed
  borrowsKeyed := h.borrowsKeyed
  backed r d hd := by rw [hv r]; exact h.backed r d hd

/-- Accounts that existed, set to anything, keep every account below `W`. -/
theorem ataRange_setAta {W : Nat} {s : State} {w : Wallet} {t : Token} {v : Option Nat}
    (h : ∀ w t b, s.ata w t = some b → w < W) (hw : w < W) :
    ∀ w' t' b, (setAta s w t v).ata w' t' = some b → w' < W := by
  intro w' t' b hb
  simp only [setAta_ata] at hb
  split at hb
  · rename_i hh; exact hh.1 ▸ hw
  · exact h w' t' b hb

/-- A step that changes no reserve, obligation or vault, and creates no account above `W`,
keeps `Inv`. -/
theorem Inv.frame {W : Nat} {s s' : State} (hinv : Inv W s)
    (hata : ∀ w t b, s'.ata w t = some b → w < W) (hr : s'.reserve = s.reserve)
    (ho : s'.obligation = s.obligation) (hv : s'.shareVault = s.shareVault) : Inv W s' where
  ataRange := hata
  reserveRange r res h := hinv.reserveRange r res (hr ▸ h)
  obligationRange o ob h := hinv.obligationRange o ob (ho ▸ h)
  reserves r res h := hinv.reserves r res (hr ▸ h)
  obligations o ob h := (hinv.obligations o ob (ho ▸ h)).congr (fun r => by rw [hv])
  vaultOwned o r v h := by rw [ho]; exact hinv.vaultOwned o r v (hv ▸ h)

/-- A step that changes one existing reserve, keeping its invariant, and no obligation or vault,
keeps `Inv`. -/
theorem Inv.reserveStep {W : Nat} {s s' : State} (hinv : Inv W s) {r : ReserveId} {res' : Reserve}
    (hrW : r < W) (hata : ∀ w t b, s'.ata w t = some b → w < W)
    (hs : s'.reserve = (setReserve s r (some res')).reserve) (hi : ReserveInv res')
    (ho : s'.obligation = s.obligation) (hv : s'.shareVault = s.shareVault) : Inv W s' where
  ataRange := hata
  reserveRange r' res'' h := by
    rw [hs] at h; simp only [setReserve_reserve] at h
    split at h
    · rename_i e; exact e ▸ hrW
    · exact hinv.reserveRange r' res'' h
  obligationRange o ob h := hinv.obligationRange o ob (ho ▸ h)
  reserves r' res'' h := by
    rw [hs] at h; simp only [setReserve_reserve] at h
    split at h
    · cases h; exact hi
    · exact hinv.reserves r' res'' h
  obligations o ob h := (hinv.obligations o ob (ho ▸ h)).congr (fun r => by rw [hv])
  vaultOwned o r v h := by rw [ho]; exact hinv.vaultOwned o r v (hv ▸ h)

/-- A step that changes obligation `o < W` and its vaults, keeping its invariant and owning its
vaults, keeps `Inv` if no other obligation or vault changes. -/
theorem Inv.obligationStep {W : Nat} {s s' : State} (hinv : Inv W s) {o : ObligationId}
    {ob' : Option Obligation} (ho : o < W) (hata : ∀ w t b, s'.ata w t = some b → w < W)
    (hres : ∀ r res, s'.reserve r = some res → r < W ∧ ReserveInv res)
    (hs : s'.obligation = (setObligation s o ob').obligation)
    (hv : ∀ o' r, o' ≠ o → s'.shareVault o' r = s.shareVault o' r)
    (hi : ∀ ob, ob' = some ob → ObligationInv s' o ob)
    (hown : ∀ r v, s'.shareVault o r = some v → ∃ ob, ob' = some ob ∧ (lookup ob.deposits r).isSome) :
    Inv W s' where
  ataRange := hata
  reserveRange r res h := (hres r res h).1
  obligationRange o' ob h := by
    rw [hs] at h; simp only [setObligation_obligation] at h
    split at h
    · rename_i e; exact e ▸ ho
    · exact hinv.obligationRange o' ob h
  reserves r res h := (hres r res h).2
  obligations o' ob h := by
    rw [hs] at h; simp only [setObligation_obligation] at h
    split at h
    · rename_i e; subst e; exact hi ob h
    · rename_i e; exact (hinv.obligations o' ob h).congr (fun r => hv o' r e)
  vaultOwned o' r v h := by
    rw [hs]; simp only [setObligation_obligation]
    split
    · rename_i e; subst e; exact hown r v h
    · rename_i e; rw [hv o' r e] at h; exact hinv.vaultOwned o' r v h

/-- Every reserve after setting one, below `W`, to a value that keeps its invariant. -/
theorem Inv.reserves_set {W : Nat} {s : State} (hinv : Inv W s) {r : ReserveId} {res' : Reserve}
    (hrW : r < W) (hi : ReserveInv res') :
    ∀ r' res, (setReserve s r (some res')).reserve r' = some res → r' < W ∧ ReserveInv res := by
  intro r' res h
  simp only [setReserve_reserve] at h
  split at h
  · rename_i e; cases h; exact ⟨e ▸ hrW, hi⟩
  · exact ⟨hinv.reserveRange r' res h, hinv.reserves r' res h⟩

/-- No collateral vault of a missing obligation exists. -/
theorem Inv.noVault {W : Nat} {s : State} (hinv : Inv W s) {o : ObligationId}
    (h : s.obligation o = none) (r : ReserveId) : s.shareVault o r = none := by
  cases hv : s.shareVault o r with
  | none => rfl
  | some v =>
    obtain ⟨ob, hob, -⟩ := hinv.vaultOwned o r v hv
    simp [h] at hob

/-- A collateral vault exists exactly for each deposit entry of an existing obligation. -/
theorem Inv.vault_iff {W : Nat} {s : State} (hinv : Inv W s) {o : ObligationId} {ob : Obligation}
    (hob : s.obligation o = some ob) (r : ReserveId) :
    (s.shareVault o r).isSome ↔ (lookup ob.deposits r).isSome := by
  constructor
  · intro h
    obtain ⟨v, hv⟩ := Option.isSome_iff_exists.mp h
    obtain ⟨ob', hob', hl⟩ := hinv.vaultOwned o r v hv
    rw [hob] at hob'; cases hob'; exact hl
  · intro h
    obtain ⟨d, hd⟩ := Option.isSome_iff_exists.mp h
    obtain ⟨v, hv, -⟩ := (hinv.obligations o ob hob).backed r d hd
    simp [hv]

end Lending
