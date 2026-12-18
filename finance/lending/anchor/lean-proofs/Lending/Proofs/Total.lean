import Lending.Proofs.Handlers

/-!
# How sums move when one account changes

A token's `total` is a sum over the first `W` wallets, reserves and obligations. These lemmas
say how it, and `minted`, move when one account changes.
-/

namespace Lending

theorem sumTo_congr {n : Nat} {f g : Nat → Nat} (h : ∀ x, x < n → f x = g x) :
    sumTo n f = sumTo n g := by
  induction n with
  | zero => rfl
  | succ n ih =>
    simp only [sumTo]
    rw [ih (fun x hx => h x (by omega)), h n (by omega)]

/-- Changing `f` at one point `k < n` changes the sum by exactly that change. -/
theorem sumTo_update {n k : Nat} {f g : Nat → Nat} (hk : k < n) (h : ∀ x, x ≠ k → f x = g x) :
    sumTo n f + g k = sumTo n g + f k := by
  induction n with
  | zero => omega
  | succ n ih =>
    simp only [sumTo]
    by_cases hkn : k = n
    · subst hkn
      rw [sumTo_congr (fun x hx => h x (by omega))]
      omega
    · have := ih (by omega)
      rw [h n (Ne.symm hkn)]
      omega

theorem le_sumTo {n k : Nat} {f : Nat → Nat} (hk : k < n) : f k ≤ sumTo n f := by
  induction n with
  | zero => omega
  | succ n ih =>
    simp only [sumTo]
    by_cases hkn : k = n
    · subst hkn; omega
    · have := ih (by omega); omega

@[simp] theorem vaultOf_none (t : Token) : vaultOf none t = 0 := rfl
@[simp] theorem vaultOf_some (res : Reserve) (t : Token) :
    vaultOf (some res) t = if res.liquidityMint = t then res.vault else 0 := rfl

@[simp] theorem total_setObligation {W : Nat} (s : State) (o v) (t : Token) :
    total W (setObligation s o v) t = total W s t := rfl
@[simp] theorem total_setMarket {W : Nat} (s : State) (m v) (t : Token) :
    total W (setMarket s m v) t = total W s t := rfl
@[simp] theorem total_setPriceFeed {W : Nat} (s : State) (m mt v) (t : Token) :
    total W (setPriceFeed s m mt v) t = total W s t := rfl
@[simp] theorem total_tick {W : Nat} (s : State) (a b) (t : Token) :
    total W (tick s a b) t = total W s t := rfl

@[simp] theorem minted_setAta (s : State) (w t₀ v) (t : Token) :
    minted (setAta s w t₀ v) t = minted s t := by cases t <;> rfl
@[simp] theorem minted_setObligation (s : State) (o v) (t : Token) :
    minted (setObligation s o v) t = minted s t := by cases t <;> rfl
@[simp] theorem minted_setShareVault (s : State) (o r v) (t : Token) :
    minted (setShareVault s o r v) t = minted s t := by cases t <;> rfl
@[simp] theorem minted_setMarket (s : State) (m v) (t : Token) :
    minted (setMarket s m v) t = minted s t := by cases t <;> rfl
@[simp] theorem minted_setPriceFeed (s : State) (m mt v) (t : Token) :
    minted (setPriceFeed s m mt v) t = minted s t := by cases t <;> rfl
@[simp] theorem minted_tick (s : State) (a b) (t : Token) :
    minted (tick s a b) t = minted s t := by cases t <;> rfl

/-- A reserve's own share supply, or 0 for no reserve. -/
def supplyOf (o : Option Reserve) : Nat :=
  match o with
  | some res => res.shareMintSupply
  | none => 0

/-- Setting reserve `r` moves only its share token's `minted`, by the change in its supply. -/
theorem minted_setReserve (s : State) (r : ReserveId) (v : Option Reserve) (t : Token) :
    minted (setReserve s r v) t + (if t = .share r then supplyOf (s.reserve r) else 0) =
      minted s t + (if t = .share r then supplyOf v else 0) := by
  cases t with
  | liq m => simp [minted]
  | share r' =>
    by_cases h : r' = r
    · subst h; simp only [minted, setReserve_reserve, ite_true, supplyOf]
      cases v <;> cases s.reserve r' <;> simp [Nat.add_comm]
    · simp [minted, h]

/-- Setting an account of a wallet `w < W` moves its token's total by the change in that
account. -/
theorem total_setAta {W : Nat} {s : State} {w : Wallet} {t₀ : Token} (v : Option Nat) (t : Token)
    (hw : w < W) :
    total W (setAta s w t₀ v) t + (if t = t₀ then (s.ata w t₀).getD 0 else 0) =
      total W s t + (if t = t₀ then v.getD 0 else 0) := by
  have hc : collateralOf W (setAta s w t₀ v) t = collateralOf W s t := by cases t <;> rfl
  unfold total
  simp only [setAta_reserve, hc]
  by_cases hm : t = t₀
  · subst hm
    have := sumTo_update (n := W) (k := w) (f := fun x => (s.ata x t).getD 0)
      (g := fun x => ((setAta s w t v).ata x t).getD 0) hw (by intro x hx; simp [hx])
    simp only [setAta_ata, and_true, ite_true] at this ⊢
    omega
  · simp only [hm, ite_false, Nat.add_zero]
    rw [sumTo_congr (g := fun x => (s.ata x t).getD 0) (fun x _ => by simp [hm])]

/-- Setting an account to a value with the same balance leaves every total unchanged, whatever
the wallet. -/
theorem total_setAta_same {W : Nat} {s : State} {w : Wallet} {t₀ : Token} {v : Option Nat}
    (hv : v.getD 0 = (s.ata w t₀).getD 0) (t : Token) :
    total W (setAta s w t₀ v) t = total W s t := by
  have hc : collateralOf W (setAta s w t₀ v) t = collateralOf W s t := by cases t <;> rfl
  unfold total
  simp only [setAta_reserve, hc]
  rw [sumTo_congr (g := fun x => (s.ata x t).getD 0)]
  intro x _
  simp only [setAta_ata]
  split
  · rename_i h; obtain ⟨rfl, rfl⟩ := h; exact hv
  · rfl

/-- Setting reserve `r < W` moves each total by the change in its liquidity vault. -/
theorem total_setReserve {W : Nat} {s : State} {r : ReserveId} (v : Option Reserve) (t : Token)
    (hr : r < W) :
    total W (setReserve s r v) t + vaultOf (s.reserve r) t = total W s t + vaultOf v t := by
  have hc : collateralOf W (setReserve s r v) t = collateralOf W s t := by cases t <;> rfl
  unfold total
  simp only [setReserve_ata, hc]
  have := sumTo_update (n := W) (k := r) (f := fun x => vaultOf (s.reserve x) t)
    (g := fun x => vaultOf ((setReserve s r v).reserve x) t) hr (by intro x hx; simp [hx])
  simp only [setReserve_reserve, ite_true] at this ⊢
  omega

/-- Setting the collateral vault of obligation `o < W` for reserve `r` moves the share token's
total by the change in that vault. -/
theorem total_setShareVault {W : Nat} {s : State} {o : ObligationId} {r : ReserveId}
    (v : Option Nat) (t : Token) (ho : o < W) :
    total W (setShareVault s o r v) t + (if t = .share r then (s.shareVault o r).getD 0 else 0) =
      total W s t + (if t = .share r then v.getD 0 else 0) := by
  unfold total
  simp only [setShareVault_ata, setShareVault_reserve]
  cases t with
  | liq m => simp [collateralOf]
  | share r' =>
    simp only [collateralOf, Token.share.injEq]
    by_cases h : r' = r
    · subst h
      have := sumTo_update (n := W) (k := o) (f := fun x => (s.shareVault x r').getD 0)
        (g := fun x => ((setShareVault s o r' v).shareVault x r').getD 0) ho
        (by intro x hx; simp [hx])
      simp only [setShareVault_shareVault, and_true, ite_true] at this ⊢
      omega
    · simp only [h, ite_false, Nat.add_zero]
      rw [sumTo_congr (f := fun x => ((setShareVault s o r v).shareVault x r').getD 0)
        (g := fun x => (s.shareVault x r').getD 0) (fun x _ => by simp [h])]

/-- Setting a collateral vault to a value with the same balance leaves every total unchanged. -/
theorem total_setShareVault_same {W : Nat} {s : State} {o : ObligationId} {r : ReserveId}
    {v : Option Nat} (hv : v.getD 0 = (s.shareVault o r).getD 0) (t : Token) :
    total W (setShareVault s o r v) t = total W s t := by
  unfold total
  simp only [setShareVault_ata, setShareVault_reserve]
  cases t with
  | liq m => rfl
  | share r' =>
    simp only [collateralOf]
    rw [sumTo_congr (f := fun x => ((setShareVault s o r v).shareVault x r').getD 0)
      (g := fun x => (s.shareVault x r').getD 0)]
    intro x _
    simp only [setShareVault_shareVault]
    split
    · rename_i h; obtain ⟨rfl, rfl⟩ := h; exact hv
    · rfl

end Lending
