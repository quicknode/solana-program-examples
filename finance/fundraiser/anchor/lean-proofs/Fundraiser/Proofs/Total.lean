import Fundraiser.Proofs.Basic

/-!
# How sums move when one account changes

A mint's `total`, and a fundraiser's `openCount` and `contributed`, are sums over the first `W`
wallets. These lemmas say how each moves when one term changes.
-/

namespace Fundraiser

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

theorem sumTo_zero (n : Nat) : sumTo n (fun _ => 0) = 0 := by
  induction n with
  | zero => rfl
  | succ n ih => simp [sumTo, ih]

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

/-! ## A mint's total -/

@[simp] theorem vaultOf_none (m : Mint) : vaultOf none m = 0 := rfl
@[simp] theorem vaultOf_some (f : Fundraiser) (m : Mint) :
    vaultOf (some f) m = if f.mint = m then f.vault else 0 := rfl

@[simp] theorem total_setContribution {W : Nat} (s : State) (w c : Wallet) (v : Option Nat)
    (m : Mint) : total W (setContribution s w c v) m = total W s m := rfl

@[simp] theorem total_tick {W : Nat} (s : State) (t : Nat) (m : Mint) :
    total W (tick s t) m = total W s m := rfl

/-- Setting an ATA of a wallet `w < W` moves its mint's total by the change in that ATA. -/
theorem total_setAta {W : Nat} {s : State} {w : Wallet} {m : Mint} (v : Option Nat) (m' : Mint)
    (hw : w < W) :
    total W (setAta s w m v) m' + (if m' = m then (s.ata w m).getD 0 else 0) =
      total W s m' + (if m' = m then v.getD 0 else 0) := by
  unfold total
  simp only [setAta_fundraiser]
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
theorem total_setAta_same {W : Nat} {s : State} {w : Wallet} {m : Mint} {v : Option Nat}
    (hv : v.getD 0 = (s.ata w m).getD 0) (m' : Mint) :
    total W (setAta s w m v) m' = total W s m' := by
  unfold total
  simp only [setAta_fundraiser]
  rw [sumTo_congr (g := fun x => (s.ata x m').getD 0)]
  intro x _
  simp only [setAta_ata]
  split
  · rename_i h; obtain ⟨rfl, rfl⟩ := h; exact hv
  · rfl

theorem total_createIfNeeded {W : Nat} (s : State) (w : Wallet) (m m' : Mint) :
    total W (createIfNeeded s w m) m' = total W s m' := by
  unfold createIfNeeded
  split
  · rename_i h; exact total_setAta_same (by simp [h]) m'
  · rfl

/-- Setting the fundraiser at `w < W` moves each total by the change in its vault. -/
theorem total_setFundraiser {W : Nat} {s : State} {w : Wallet} (f : Option Fundraiser) (m : Mint)
    (hw : w < W) :
    total W (setFundraiser s w f) m + vaultOf (s.fundraiser w) m = total W s m + vaultOf f m := by
  unfold total
  simp only [setFundraiser_ata]
  have := sumTo_update (n := W) (k := w) (f := fun x => vaultOf (s.fundraiser x) m)
    (g := fun x => vaultOf ((setFundraiser s w f).fundraiser x) m) hw (by intro x hx; simp [hx])
  simp only [setFundraiser_fundraiser, ite_true] at this ⊢
  omega

/-- Two different wallets' ATAs for one mint hold at most its total between them. -/
theorem two_atas_le_total {W : Nat} {s : State} {w w' : Wallet} {m : Mint} {b b' : Nat}
    (hw : w < W) (hw' : w' < W) (hne : w ≠ w') (h : s.ata w m = some b) (h' : s.ata w' m = some b') :
    b + b' ≤ total W s m := by
  unfold total
  have := two_le_sumTo (f := fun x => (s.ata x m).getD 0) hw hw' hne
  simp only [h, h', Option.getD_some] at this
  omega

/-- A wallet's ATA and a vault of the same mint hold at most its total between them. -/
theorem ata_vault_le_total {W : Nat} {s : State} {w maker : Wallet} {f : Fundraiser}
    (hw : w < W) (hm : maker < W) (hF : s.fundraiser maker = some f) :
    (s.ata w f.mint).getD 0 + f.vault ≤ total W s f.mint := by
  unfold total
  have h1 := le_sumTo (f := fun x => (s.ata x f.mint).getD 0) hw
  have h2 := le_sumTo (f := fun x => vaultOf (s.fundraiser x) f.mint) hm
  simp only [hF, vaultOf_some, ite_true] at h1 h2
  omega

/-! ## A fundraiser's contributions -/

@[simp] theorem isOpen_none : isOpen none = 0 := rfl
@[simp] theorem isOpen_some (a : Nat) : isOpen (some a) = 1 := rfl

/-- `openCount` and `contributed` read only the contributions. -/
theorem openCount_congr {W : Nat} {s s' : State} {m : Wallet}
    (h : ∀ c, s'.contribution m c = s.contribution m c) : openCount W s' m = openCount W s m := by
  unfold openCount; exact sumTo_congr (fun c _ => by rw [h c])

theorem contributed_congr {W : Nat} {s s' : State} {m : Wallet}
    (h : ∀ c, s'.contribution m c = s.contribution m c) : contributed W s' m = contributed W s m := by
  unfold contributed; exact sumTo_congr (fun c _ => by rw [h c])

/-- Setting the contribution at `m` and `c < W` moves `m`'s count by the change in whether it is
open. -/
theorem openCount_setContribution {W : Nat} {s : State} {m c : Wallet} (v : Option Nat)
    (hc : c < W) :
    openCount W (setContribution s m c v) m + isOpen (s.contribution m c) =
      openCount W s m + isOpen v := by
  unfold openCount
  have := sumTo_update (n := W) (k := c) (f := fun x => isOpen (s.contribution m x))
    (g := fun x => isOpen ((setContribution s m c v).contribution m x)) hc
    (by intro x hx; simp [hx])
  simp only [setContribution_contribution, true_and, ite_true] at this ⊢
  omega

/-- Setting the contribution at `m` and `c < W` moves `m`'s sum by the change in its amount. -/
theorem contributed_setContribution {W : Nat} {s : State} {m c : Wallet} (v : Option Nat)
    (hc : c < W) :
    contributed W (setContribution s m c v) m + (s.contribution m c).getD 0 =
      contributed W s m + v.getD 0 := by
  unfold contributed
  have := sumTo_update (n := W) (k := c) (f := fun x => (s.contribution m x).getD 0)
    (g := fun x => ((setContribution s m c v).contribution m x).getD 0) hc
    (by intro x hx; simp [hx])
  simp only [setContribution_contribution, true_and, ite_true] at this ⊢
  omega

@[simp] theorem openCount_setAta {W : Nat} (s : State) (w : Wallet) (mt : Mint) (v : Option Nat)
    (m : Wallet) : openCount W (setAta s w mt v) m = openCount W s m := rfl
@[simp] theorem openCount_setFundraiser {W : Nat} (s : State) (w : Wallet) (f : Option Fundraiser)
    (m : Wallet) : openCount W (setFundraiser s w f) m = openCount W s m := rfl
@[simp] theorem contributed_setAta {W : Nat} (s : State) (w : Wallet) (mt : Mint) (v : Option Nat)
    (m : Wallet) : contributed W (setAta s w mt v) m = contributed W s m := rfl
@[simp] theorem contributed_setFundraiser {W : Nat} (s : State) (w : Wallet)
    (f : Option Fundraiser) (m : Wallet) :
    contributed W (setFundraiser s w f) m = contributed W s m := rfl

theorem openCount_setContribution_eq {W : Nat} {s : State} {m c : Wallet} {v : Option Nat}
    (hc : c < W) :
    openCount W (setContribution s m c v) m = openCount W s m + isOpen v - isOpen (s.contribution m c) := by
  have := openCount_setContribution (s := s) (m := m) v hc
  omega

theorem contributed_setContribution_eq {W : Nat} {s : State} {m c : Wallet} {v : Option Nat}
    (hc : c < W) :
    contributed W (setContribution s m c v) m =
      contributed W s m + v.getD 0 - (s.contribution m c).getD 0 := by
  have := contributed_setContribution (s := s) (m := m) v hc
  omega

theorem le_contributed {W : Nat} {s : State} {m c : Wallet} {a : Nat} (hc : c < W)
    (h : s.contribution m c = some a) : a ≤ contributed W s m := by
  unfold contributed
  have := le_sumTo (f := fun x => (s.contribution m x).getD 0) hc
  simpa [h] using this

theorem open_le_openCount {W : Nat} {s : State} {m c : Wallet} {a : Nat} (hc : c < W)
    (h : s.contribution m c = some a) : 1 ≤ openCount W s m := by
  unfold openCount
  have := le_sumTo (f := fun x => isOpen (s.contribution m x)) hc
  simpa [h] using this

/-- With no contributions at `m`, the count and the sum are zero. -/
theorem openCount_none {W : Nat} {s : State} {m : Wallet} (h : ∀ c, s.contribution m c = none) :
    openCount W s m = 0 := by
  unfold openCount
  rw [sumTo_congr (g := fun _ => 0) (fun c _ => by simp [h c])]
  exact sumTo_zero W

theorem contributed_none {W : Nat} {s : State} {m : Wallet} (h : ∀ c, s.contribution m c = none) :
    contributed W s m = 0 := by
  unfold contributed
  rw [sumTo_congr (g := fun _ => 0) (fun c _ => by simp [h c])]
  exact sumTo_zero W

/-- A count of zero means no wallet below `W` has an open contribution. -/
theorem openCount_eq_zero {W : Nat} {s : State} {m c : Wallet} (h : openCount W s m = 0)
    (hc : c < W) : s.contribution m c = none := by
  cases hC : s.contribution m c with
  | none => rfl
  | some a => have := open_le_openCount hc hC; omega

end Fundraiser
