import Escrow.Proofs.Basic

/-!
# How a mint's total moves when one account changes
-/

namespace Escrow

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

theorem two_le_sumTo {n a b : Nat} {f : Nat → Nat} (ha : a < n) (hb : b < n) (hab : a ≠ b) :
    f a + f b ≤ sumTo n f := by
  induction n with
  | zero => omega
  | succ n ih =>
    simp only [sumTo]
    by_cases han : a = n
    · subst han; have := le_sumTo (f := f) (show b < a by omega); omega
    · by_cases hbn : b = n
      · subst hbn; have := le_sumTo (f := f) (show a < b by omega); omega
      · have := ih (by omega) (by omega); omega

@[simp] theorem vaultOf_none (m : Mint) : vaultOf none m = 0 := rfl
@[simp] theorem vaultOf_some (o : Offer) (m : Mint) :
    vaultOf (some o) m = if o.mintA = m then o.vault else 0 := rfl

/-- Setting an ATA of a wallet `w < W` moves its mint's total by the change in that ATA. -/
theorem total_setAta {W I : Nat} {s : State} {w : Wallet} {m : Mint} (v : Option Nat) (m' : Mint)
    (hw : w < W) :
    total W I (setAta s w m v) m' + (if m' = m then (s.ata w m).getD 0 else 0) =
      total W I s m' + (if m' = m then v.getD 0 else 0) := by
  unfold total
  simp only [setAta_offer]
  by_cases hm : m' = m
  · subst hm
    have := sumTo_update (n := W) (k := w) (f := fun x => (s.ata x m').getD 0)
      (g := fun x => ((setAta s w m' v).ata x m').getD 0) hw (by intro x hx; simp [hx])
    simp only [setAta_ata, and_true, ite_true] at this ⊢
    omega
  · simp only [hm, ite_false, Nat.add_zero]
    rw [sumTo_congr (g := fun x => (s.ata x m').getD 0) (fun x _ => by simp [hm])]

/-- Setting an ATA to a value with the same balance (creating an empty one, closing an empty one)
leaves every total unchanged, whatever the wallet. -/
theorem total_setAta_same {W I : Nat} {s : State} {w : Wallet} {m : Mint} {v : Option Nat}
    (hv : v.getD 0 = (s.ata w m).getD 0) (m' : Mint) :
    total W I (setAta s w m v) m' = total W I s m' := by
  unfold total
  simp only [setAta_offer]
  rw [sumTo_congr (g := fun x => (s.ata x m').getD 0)]
  intro x _
  simp only [setAta_ata]
  split
  · rename_i h; obtain ⟨rfl, rfl⟩ := h; exact hv
  · rfl

theorem total_createIfNeeded {W I : Nat} (s : State) (w : Wallet) (m m' : Mint) :
    total W I (createIfNeeded s w m) m' = total W I s m' := by
  unfold createIfNeeded
  split
  · rename_i h; exact total_setAta_same (by simp [h]) m'
  · rfl

/-- Setting the offer at `w < W`, `i < I` moves each total by the change in its vault. -/
theorem total_setOffer {W I : Nat} {s : State} {w : Wallet} {i : Nat} (o : Option Offer) (m : Mint)
    (hw : w < W) (hi : i < I) :
    total W I (setOffer s w i o) m + vaultOf (s.offer w i) m = total W I s m + vaultOf o m := by
  unfold total
  simp only [setOffer_ata]
  have inner := sumTo_update (n := I) (k := i) (f := fun x => vaultOf (s.offer w x) m)
    (g := fun x => vaultOf ((setOffer s w i o).offer w x) m) hi (by intro x hx; simp [hx])
  have outer := sumTo_update (n := W) (k := w)
    (f := fun y => sumTo I (fun x => vaultOf (s.offer y x) m))
    (g := fun y => sumTo I (fun x => vaultOf ((setOffer s w i o).offer y x) m)) hw
    (by intro y hy; simp [hy])
  simp only [setOffer_offer, and_true, ite_true] at inner outer ⊢
  omega

/-- Every ATA balance of a wallet `w < W` is at most its mint's total. -/
theorem ata_le_total {W I : Nat} {s : State} {w : Wallet} {m : Mint} {b : Nat} (hw : w < W)
    (h : s.ata w m = some b) : b ≤ total W I s m := by
  unfold total
  have := le_sumTo (f := fun x => (s.ata x m).getD 0) hw
  simp only [h, Option.getD_some] at this
  omega

/-- Two different wallets' ATAs for one mint hold at most its total between them. -/
theorem two_atas_le_total {W I : Nat} {s : State} {w w' : Wallet} {m : Mint} {b b' : Nat}
    (hw : w < W) (hw' : w' < W) (hne : w ≠ w') (h : s.ata w m = some b) (h' : s.ata w' m = some b') :
    b + b' ≤ total W I s m := by
  unfold total
  have := two_le_sumTo (f := fun x => (s.ata x m).getD 0) hw hw' hne
  simp only [h, h', Option.getD_some] at this
  omega

/-- An ATA and an open vault of the same mint hold at most its total between them. -/
theorem ata_vault_le_total {W I : Nat} {s : State} {w maker : Wallet} {id : Nat} {o : Offer}
    {b : Nat} (hw : w < W) (hm : maker < W) (hi : id < I) (h : s.ata w o.mintA = some b)
    (hO : s.offer maker id = some o) : b + o.vault ≤ total W I s o.mintA := by
  unfold total
  have h1 := le_sumTo (f := fun x => (s.ata x o.mintA).getD 0) hw
  have h2 := le_sumTo (f := fun x => vaultOf (s.offer maker x) o.mintA) hi
  have h3 := le_sumTo (f := fun y => sumTo I (fun x => vaultOf (s.offer y x) o.mintA)) hm
  simp only [h, hO, Option.getD_some, vaultOf_some, ite_true] at h1 h2 h3
  omega

end Escrow
