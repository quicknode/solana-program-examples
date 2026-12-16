import Fundraiser.Proofs.Total

/-!
# Every run conserves each mint and keeps every fundraiser's books

`Inv` is what holds in every reachable state: each open fundraiser started no later than now,
counts its open contributions exactly, and while unclaimed has `current` equal to the sum of its
contributions and a vault holding at least that; a claimed one met its target; a contribution
exists only while its fundraiser does; each mint's total fits in a `u64`. `step_total` shows no
step creates or destroys a token, and `reachable_inv` that `Inv` holds after any run.
-/

namespace Fundraiser

/-- A run starts with no fundraisers, no contributions, and every mint's total in a `u64`, as
the token program guarantees: a mint's supply is a `u64`, and the total is part of it. -/
structure Init (W : Nat) (s : State) : Prop where
  noFundraisers : ∀ m, s.fundraiser m = none
  noContributions : ∀ m c, s.contribution m c = none
  supply : ∀ mint, total W s mint < u64Limit

/-- What holds for the open fundraiser `f` at maker `m`. -/
structure FundraiserInv (W : Nat) (s : State) (m : Wallet) (f : Fundraiser) : Prop where
  /-- It started no later than now. -/
  startLeNow : f.start ≤ s.now
  /-- `open_contributions` counts exactly the open contributions to it. -/
  openCount : f.openContributions = openCount W s m
  /-- While unclaimed, `current_amount` is the sum of the contributions' amounts. -/
  current : f.claimed = false → f.current = contributed W s m
  /-- While unclaimed, the vault holds at least `current_amount`. -/
  backed : f.claimed = false → f.current ≤ f.vault
  /-- Once claimed, it had met its target. -/
  claimedMet : f.claimed = true → f.target ≤ f.current

structure Inv (W : Nat) (s : State) : Prop where
  /-- Fundraisers exist only at wallets the run uses. -/
  range : ∀ m f, s.fundraiser m = some f → m < W
  /-- A contribution exists only from a wallet the run uses, and only while its fundraiser
  exists. -/
  contributionRange : ∀ m c a, s.contribution m c = some a → c < W ∧ (s.fundraiser m).isSome
  fundraisers : ∀ m f, s.fundraiser m = some f → FundraiserInv W s m f
  supply : ∀ mint, total W s mint < u64Limit

theorem Init.inv {W : Nat} {s : State} (h : Init W s) : Inv W s where
  range m f hf := by simp [h.noFundraisers m] at hf
  contributionRange m c a hc := by simp [h.noContributions m c] at hc
  fundraisers m f hf := by simp [h.noFundraisers m] at hf
  supply := h.supply

theorem FundraiserInv.congr {W : Nat} {s s' : State} {m : Wallet} {f : Fundraiser}
    (h : FundraiserInv W s m f) (hC : ∀ c, s'.contribution m c = s.contribution m c)
    (hnow : s.now ≤ s'.now) : FundraiserInv W s' m f where
  startLeNow := Nat.le_trans h.startLeNow hnow
  openCount := by rw [openCount_congr hC]; exact h.openCount
  current hc := by rw [contributed_congr hC]; exact h.current hc
  backed := h.backed
  claimedMet := h.claimedMet

/-- No contribution exists at a maker with no fundraiser. -/
theorem Inv.noContribution {W : Nat} {s : State} (hinv : Inv W s) {m : Wallet}
    (hF : s.fundraiser m = none) (c : Wallet) : s.contribution m c = none := by
  cases hC : s.contribution m c with
  | none => rfl
  | some a => have := (hinv.contributionRange m c a hC).2; simp [hF] at this

/-- A step that touches only the fundraiser and contributions at `m₀` keeps `Inv` if it keeps
it at `m₀`. -/
theorem inv_of_local {W : Nat} {s s' : State} {m₀ : Wallet} (hinv : Inv W s)
    (hnow : s'.now = s.now)
    (hF : ∀ m, m ≠ m₀ → s'.fundraiser m = s.fundraiser m)
    (hC : ∀ m c, m ≠ m₀ → s'.contribution m c = s.contribution m c)
    (hsupply : ∀ mint, total W s' mint < u64Limit)
    (h₀ : ∀ f, s'.fundraiser m₀ = some f → m₀ < W ∧ FundraiserInv W s' m₀ f)
    (hc₀ : ∀ c a, s'.contribution m₀ c = some a → c < W ∧ (s'.fundraiser m₀).isSome) :
    Inv W s' where
  range m f hf := by
    by_cases hm : m = m₀
    · subst hm; exact (h₀ f hf).1
    · rw [hF m hm] at hf; exact hinv.range m f hf
  contributionRange m c a hc := by
    by_cases hm : m = m₀
    · subst hm; exact hc₀ c a hc
    · rw [hC m c hm] at hc; rw [hF m hm]; exact hinv.contributionRange m c a hc
  fundraisers m f hf := by
    by_cases hm : m = m₀
    · subst hm; exact (h₀ f hf).2
    · rw [hF m hm] at hf
      exact (hinv.fundraisers m f hf).congr (fun c => hC m c hm) (by rw [hnow]; exact Nat.le_refl _)
  supply := hsupply

/-- A step that leaves every fundraiser and contribution alone and does not turn the clock back
keeps `Inv`. -/
theorem inv_of_frame {W : Nat} {s s' : State} (hinv : Inv W s) (hnow : s.now ≤ s'.now)
    (hF : s'.fundraiser = s.fundraiser) (hC : s'.contribution = s.contribution)
    (hsupply : ∀ mint, total W s' mint < u64Limit) : Inv W s' where
  range m f hf := by rw [hF] at hf; exact hinv.range m f hf
  contributionRange m c a hc := by rw [hC] at hc; rw [hF]; exact hinv.contributionRange m c a hc
  fundraisers m f hf := by
    rw [hF] at hf; exact (hinv.fundraisers m f hf).congr (fun c => by rw [hC]) hnow
  supply := hsupply

/-- No step creates or destroys a token of any mint. -/
theorem step_total {W : Nat} {s s' : State} (hinv : Inv W s) (h : Step W s s') (mint : Mint) :
    total W s' mint = total W s mint := by
  cases h with
  | initializeFundraiser maker mt amount duration hw h =>
    obtain ⟨hF, -, rfl⟩ := initializeFundraiser_eq_ok h
    have h1 := total_setFundraiser (s := s) (some
      { mint := mt, target := amount, current := 0, start := s.now, duration, claimed := false,
        openContributions := 0, vault := 0 }) mint hw
    simp only [hF, vaultOf_none, vaultOf_some, ite_self] at h1
    omega
  | contribute c m amount hc h =>
    obtain ⟨f, b, hF, hb, -, -, -, hle, rfl⟩ := contribute_eq_ok h
    have hm := hinv.range m f hF
    have h1 := total_setAta (W := W) (s := s) (w := c) (m := f.mint) (some (b - amount)) mint hc
    have h2 := total_setFundraiser (s := setAta s c f.mint (some (b - amount)))
      (some { f with
        current := f.current + amount,
        openContributions := openedAfter f.openContributions (s.contribution m c),
        vault := f.vault + amount }) mint hm
    simp only [total_setContribution, setAta_fundraiser, hF, hb, vaultOf_some, Option.getD_some]
      at h1 h2 ⊢
    by_cases hmt : f.mint = mint
    · subst hmt; simp at h1 h2; omega
    · simp [hmt, Ne.symm hmt] at h1 h2; omega
  | checkContributions signer m h =>
    obtain ⟨f, hF, -, -, -, -, rfl⟩ := checkContributions_eq_ok.mp h
    have hm := hinv.range m f hF
    have h1 := total_setAta (W := W) (s := s) (w := m) (m := f.mint)
      (some ((s.ata m f.mint).getD 0 + f.vault)) mint hm
    have h2 := total_setFundraiser (s := setAta s m f.mint (some ((s.ata m f.mint).getD 0 + f.vault)))
      (some { f with claimed := true, vault := 0 }) mint hm
    simp only [setAta_fundraiser, hF, vaultOf_some, Option.getD_some] at h1 h2
    by_cases hmt : f.mint = mint
    · subst hmt; simp at h1 h2; omega
    · simp [hmt, Ne.symm hmt] at h1 h2; omega
  | refund c m h =>
    obtain ⟨f, a, b, hF, hC, hb, -, -, -, -, -, -, rfl⟩ := refund_eq_ok.mp h
    have hm := hinv.range m f hF
    have hc := (hinv.contributionRange m c a hC).1
    have h1 := total_setAta (W := W) (s := s) (w := c) (m := f.mint) (some (b + a)) mint hc
    have h2 := total_setFundraiser (s := setAta s c f.mint (some (b + a)))
      (some { f with
        current := f.current - a, openContributions := f.openContributions - 1,
        vault := f.vault - a }) mint hm
    simp only [total_setContribution, setAta_fundraiser, hF, hb, vaultOf_some, Option.getD_some]
      at h1 h2 ⊢
    obtain ⟨-, -, -, -, -, hav, -⟩ := (show f.duration ≤ elapsedDays s f ∧ f.current < f.target ∧
      a ≤ f.current ∧ f.openContributions ≠ 0 ∧ True ∧ a ≤ f.vault ∧ True by
        obtain ⟨_, _, _, hF', hC', _, h1, h2, h3, h4, h5, -⟩ := refund_eq_ok.mp h
        rw [hF] at hF'; cases hF'; rw [hC] at hC'; cases hC'
        exact ⟨h1, h2, h3, h4, trivial, h5, trivial⟩)
    by_cases hmt : f.mint = mint
    · subst hmt; simp at h1 h2; omega
    · simp [hmt, Ne.symm hmt] at h1 h2; omega
  | closeFundraiser signer m h =>
    obtain ⟨f, hF, -, -, -, -, rfl⟩ := closeFundraiser_eq_ok h
    have hm := hinv.range m f hF
    have h1 := total_setAta (W := W) (s := s) (w := m) (m := f.mint)
      (some ((s.ata m f.mint).getD 0 + f.vault)) mint hm
    have h2 := total_setFundraiser (s := setAta s m f.mint (some ((s.ata m f.mint).getD 0 + f.vault)))
      none mint hm
    simp only [setAta_fundraiser, hF, vaultOf_some, vaultOf_none, Option.getD_some] at h1 h2
    by_cases hmt : f.mint = mint
    · subst hmt; simp at h1 h2; omega
    · simp [hmt, Ne.symm hmt] at h1 h2; omega
  | closeContribution c m h =>
    obtain ⟨f, a, hF, -, -, -, rfl⟩ := closeContribution_eq_ok h
    have hm := hinv.range m f hF
    have h1 := total_setFundraiser (s := s)
      (some { f with openContributions := f.openContributions - 1 }) mint hm
    simp only [total_setContribution, hF, vaultOf_some] at h1 ⊢
    omega
  | transfer src dst mt amount hs hd h =>
    obtain ⟨hne, b, c, hb, hle, hc, rfl⟩ := transfer_eq_ok h
    have h1 := total_setAta (W := W) (s := s) (w := src) (m := mt) (some (b - amount)) mint hs
    have h2 := total_setAta (W := W) (s := setAta s src mt (some (b - amount))) (w := dst) (m := mt)
      (some (c + amount)) mint hd
    simp only [hb, setAta_ata, Ne.symm hne, false_and, ite_false, hc, Option.getD_some] at h1 h2
    by_cases hm : mint = mt
    · subst hm; simp at h1 h2; omega
    · simp [hm] at h1 h2; omega
  | donate src m amount hs h =>
    obtain ⟨f, b, hF, hb, hle, rfl⟩ := donate_eq_ok h
    have hm := hinv.range m f hF
    have h1 := total_setAta (W := W) (s := s) (w := src) (m := f.mint) (some (b - amount)) mint hs
    have h2 := total_setFundraiser (s := setAta s src f.mint (some (b - amount)))
      (some { f with vault := f.vault + amount }) mint hm
    simp only [hb, setAta_fundraiser, hF, Option.getD_some, vaultOf_some] at h1 h2
    by_cases hmt : f.mint = mint
    · subst hmt; simp at h1 h2; omega
    · simp [hmt, Ne.symm hmt] at h1 h2; omega
  | createAta w mt hw h =>
    obtain ⟨hA, rfl⟩ := createAta_eq_ok h
    exact total_setAta_same (by simp [hA]) mint
  | closeAta w mt h =>
    obtain ⟨hA, rfl⟩ := closeAta_eq_ok h
    exact total_setAta_same (by simp [hA]) mint
  | tick t ht => rfl

/-- `Inv` survives every step. -/
theorem step_inv {W : Nat} {s s' : State} (hinv : Inv W s) (h : Step W s s') : Inv W s' := by
  have hsupply : ∀ mint, total W s' mint < u64Limit := fun mint => by
    rw [step_total hinv h mint]; exact hinv.supply mint
  cases h with
  | initializeFundraiser maker mt amount duration hw h =>
    obtain ⟨hF, -, rfl⟩ := initializeFundraiser_eq_ok h
    have hnone := hinv.noContribution hF
    refine inv_of_local (m₀ := maker) hinv rfl (fun m hm => by simp [hm]) (fun m c _ => rfl)
      hsupply ?_ ?_
    · intro f hf
      simp only [setFundraiser_fundraiser, ite_true, Option.some.injEq] at hf
      subst hf
      refine ⟨hw, ⟨Nat.le_refl _, ?_, ?_, fun _ => Nat.le_refl _, fun h => by cases h⟩⟩
      · exact (openCount_none hnone).symm
      · intro _; exact (contributed_none hnone).symm
    · intro c a hc; simp [hnone c] at hc
  | contribute c m amount hc h =>
    obtain ⟨f, b, hF, hb, -, hcl, -, hle, rfl⟩ := contribute_eq_ok h
    have fi := hinv.fundraisers m f hF
    refine inv_of_local (m₀ := m) hinv rfl (fun m' hm => by simp [hm]) (fun m' c' hm => by simp [hm])
      hsupply ?_ ?_
    · intro f' hf
      simp only [setContribution_fundraiser, setFundraiser_fundraiser, ite_true,
        Option.some.injEq] at hf
      subst hf
      have hopen := fi.openCount
      have hcur := fi.current hcl
      have hbk := fi.backed hcl
      refine ⟨hinv.range m f hF, ⟨fi.startLeNow, ?_, ?_, ?_, ?_⟩⟩
      · rw [openCount_setContribution_eq hc]
        simp only [openCount_setFundraiser, openCount_setAta, setFundraiser_contribution,
          setAta_contribution, isOpen_some]
        cases hP : s.contribution m c <;> simp [openedAfter] <;> omega
      · intro _
        rw [contributed_setContribution_eq hc]
        simp only [contributed_setFundraiser, contributed_setAta, setFundraiser_contribution,
          setAta_contribution, Option.getD_some]
        omega
      · intro _; simp only; omega
      · intro h; simp only at h; rw [hcl] at h; cases h
    · intro c' a hc'
      simp only [setContribution_fundraiser, setFundraiser_fundraiser, ite_true,
        Option.isSome_some, and_true]
      simp only [setContribution_contribution, true_and] at hc'
      by_cases hcc : c' = c
      · exact hcc ▸ hc
      · simp only [hcc, ite_false, setFundraiser_contribution, setAta_contribution] at hc'
        exact (hinv.contributionRange m c' a hc').1
  | checkContributions signer m h =>
    obtain ⟨f, hF, -, hcl, htg, -, rfl⟩ := checkContributions_eq_ok.mp h
    have fi := hinv.fundraisers m f hF
    refine inv_of_local (m₀ := m) hinv rfl (fun m' hm => by simp [hm]) (fun m' c' hm => rfl)
      hsupply ?_ ?_
    · intro f' hf
      simp only [setFundraiser_fundraiser, ite_true, Option.some.injEq] at hf
      subst hf
      refine ⟨hinv.range m f hF, ⟨fi.startLeNow, ?_, (fun h => by simp at h),
        (fun h => by simp at h), fun _ => htg⟩⟩
      exact fi.openCount.trans (openCount_congr (fun _ => rfl)).symm
    · intro c a hc
      simp only [setFundraiser_contribution, setAta_contribution] at hc
      simp [(hinv.contributionRange m c a hc).1]
  | refund c m h =>
    obtain ⟨f, a, b, hF, hC, hb, -, hlt, hac, hopen0, hav, -, rfl⟩ := refund_eq_ok.mp h
    have fi := hinv.fundraisers m f hF
    have hc := (hinv.contributionRange m c a hC).1
    have hcl : f.claimed = false := by
      cases hcf : f.claimed
      · rfl
      · have := fi.claimedMet hcf; omega
    refine inv_of_local (m₀ := m) hinv rfl (fun m' hm => by simp [hm]) (fun m' c' hm => by simp [hm])
      hsupply ?_ ?_
    · intro f' hf
      simp only [setContribution_fundraiser, setFundraiser_fundraiser, ite_true,
        Option.some.injEq] at hf
      subst hf
      have hopen := fi.openCount
      have hcur := fi.current hcl
      have hbk := fi.backed hcl
      refine ⟨hinv.range m f hF, ⟨fi.startLeNow, ?_, ?_, ?_, ?_⟩⟩
      · rw [openCount_setContribution_eq hc]
        simp only [openCount_setFundraiser, openCount_setAta, setFundraiser_contribution,
          setAta_contribution, hC, isOpen_some, isOpen_none]
        omega
      · intro _
        rw [contributed_setContribution_eq hc]
        simp only [contributed_setFundraiser, contributed_setAta, setFundraiser_contribution,
          setAta_contribution, hC, Option.getD_some, Option.getD_none]
        omega
      · intro _; simp only; omega
      · intro h; simp only at h; rw [hcl] at h; cases h
    · intro c' a' hc'
      simp only [setContribution_contribution, true_and] at hc'
      by_cases hcc : c' = c
      · simp [hcc] at hc'
      · simp only [hcc, ite_false, setFundraiser_contribution, setAta_contribution] at hc'
        simp [(hinv.contributionRange m c' a' hc').1]
  | closeFundraiser signer m h =>
    obtain ⟨f, hF, -, hopen0, -, -, rfl⟩ := closeFundraiser_eq_ok h
    have fi := hinv.fundraisers m f hF
    have hm := hinv.range m f hF
    refine inv_of_local (m₀ := m) hinv rfl (fun m' hm => by simp [hm]) (fun m' c' hm => rfl)
      hsupply ?_ ?_
    · intro f' hf; simp at hf
    · intro c a hc
      simp only [setFundraiser_contribution, setAta_contribution] at hc
      have hcW := (hinv.contributionRange m c a hc).1
      have := openCount_eq_zero (fi.openCount.symm.trans hopen0) hcW
      rw [this] at hc; cases hc
  | closeContribution c m h =>
    obtain ⟨f, a, hF, hcl, hC, hopen0, rfl⟩ := closeContribution_eq_ok h
    have fi := hinv.fundraisers m f hF
    have hc := (hinv.contributionRange m c a hC).1
    refine inv_of_local (m₀ := m) hinv rfl (fun m' hm => by simp [hm]) (fun m' c' hm => by simp [hm])
      hsupply ?_ ?_
    · intro f' hf
      simp only [setContribution_fundraiser, setFundraiser_fundraiser, ite_true,
        Option.some.injEq] at hf
      subst hf
      have hopen := fi.openCount
      refine ⟨hinv.range m f hF, ⟨fi.startLeNow, ?_, ?_, ?_, fun _ => fi.claimedMet hcl⟩⟩
      · rw [openCount_setContribution_eq hc]
        simp only [openCount_setFundraiser, setFundraiser_contribution, hC, isOpen_some,
          isOpen_none]
        omega
      · intro h; simp only at h; rw [hcl] at h; cases h
      · intro h; simp only at h; rw [hcl] at h; cases h
    · intro c' a' hc'
      simp only [setContribution_contribution, true_and] at hc'
      by_cases hcc : c' = c
      · simp [hcc] at hc'
      · simp only [hcc, ite_false, setFundraiser_contribution] at hc'
        simp [(hinv.contributionRange m c' a' hc').1]
  | transfer src dst mt amount hs hd h =>
    obtain ⟨-, b, c, -, -, -, rfl⟩ := transfer_eq_ok h
    exact inv_of_frame hinv (Nat.le_refl _) rfl rfl hsupply
  | donate src m amount hs h =>
    obtain ⟨f, b, hF, hb, hle, rfl⟩ := donate_eq_ok h
    have fi := hinv.fundraisers m f hF
    refine inv_of_local (m₀ := m) hinv rfl (fun m' hm => by simp [hm]) (fun m' c' hm => rfl)
      hsupply ?_ ?_
    · intro f' hf
      simp only [setFundraiser_fundraiser, ite_true, Option.some.injEq] at hf
      subst hf
      have hbk := fi.backed
      refine ⟨hinv.range m f hF, ⟨fi.startLeNow, ?_, fi.current, ?_, fi.claimedMet⟩⟩
      · exact fi.openCount.trans (openCount_congr (fun _ => rfl)).symm
      · intro h; have := hbk h; simp only; omega
    · intro c a hc
      simp only [setFundraiser_contribution, setAta_contribution] at hc
      simp [(hinv.contributionRange m c a hc).1]
  | createAta w mt hw h =>
    obtain ⟨-, rfl⟩ := createAta_eq_ok h
    exact inv_of_frame hinv (Nat.le_refl _) rfl rfl hsupply
  | closeAta w mt h =>
    obtain ⟨-, rfl⟩ := closeAta_eq_ok h
    exact inv_of_frame hinv (Nat.le_refl _) rfl rfl hsupply
  | tick t ht => exact inv_of_frame hinv ht rfl rfl hsupply

/-- **Every reachable state satisfies `Inv`**: after any sequence of the program's instructions,
token transfers, donations to vaults, ATA creations and closures, and clock ticks, by anyone and
in any order, every open fundraiser started no later than now, `open_contributions` counts
exactly its open contributions, and while it is unclaimed `current_amount` is the sum of their
amounts and the vault holds at least that. Every contribution belongs to an open fundraiser. -/
theorem reachable_inv {W : Nat} {s₀ s : State} (h₀ : Init W s₀) (h : Reachable W s₀ s) :
    Inv W s := by
  induction h with
  | init => exact h₀.inv
  | step _ hs ih => exact step_inv ih hs

/-- **No run creates or destroys a token**: every mint's total is what it was at the start. -/
theorem reachable_total {W : Nat} {s₀ s : State} (h₀ : Init W s₀) (h : Reachable W s₀ s)
    (m : Mint) : total W s m = total W s₀ m := by
  induction h with
  | init => rfl
  | step hr hs ih => rw [step_total (reachable_inv h₀ hr) hs m, ih]

/-- **A new fundraiser starts with no contributions.** On a reachable state, right after
`initialize_fundraiser` no contribution to the new fundraiser exists, so none left over from an
earlier fundraiser at the same maker can count toward it. -/
theorem initialize_no_contributions {W : Nat} {s s' : State} (hinv : Inv W s) {maker : Wallet}
    {mint : Mint} {amount duration : Nat}
    (h : initializeFundraiser s maker mint amount duration = .ok s') (c : Wallet) :
    s'.contribution maker c = none := by
  obtain ⟨hF, -, rfl⟩ := initializeFundraiser_eq_ok h
  exact hinv.noContribution hF c

end Fundraiser
