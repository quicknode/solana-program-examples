import Fundraiser.Proofs.Invariant

/-!
# What each party is guaranteed

* `refund_succeeds_iff`: on every reachable state, `refund` succeeds exactly when the fundraiser
  has ended below its target and the contribution and the contributor's ATA exist.
  `refund_pays` says what it then moves, and that it moves nothing else.
* `claim_requires_target` and `claim_succeeds_iff`: `check_contributions` succeeds only for the
  maker of an unclaimed fundraiser whose `current` has reached its target, and on every reachable
  state always does then; it pays the whole vault to the maker.
* `contribute_window`: a successful `contribute` went to an unclaimed fundraiser inside its
  window and moved exactly `amount`.
* `close_requires`: a successful `close_fundraiser` left no contribution behind and, if
  unclaimed, came after the end of a failed raise that had refunded everything.
* `no_refund_after_target` and `met_target_only_claim_moves`: once `current` reaches the target,
  no refund succeeds, and only the maker's claim can take tokens out of the vault.
-/

namespace Fundraiser

/-- **When a refund succeeds.** On a reachable state, `refund` for `c`'s contribution to the
fundraiser at `m` succeeds exactly when the fundraiser exists, has ended, is below its target,
and `c`'s contribution and ATA for the fundraiser's mint exist. Whether it is claimed does not
matter: a claimed fundraiser met its target. None of the program's arithmetic checks and no
transfer can stop it. -/
theorem refund_succeeds_iff {W : Nat} {s : State} (hinv : Inv W s) {c m : Wallet} :
    (∃ s', refund s c m = .ok s') ↔
      ∃ f, s.fundraiser m = some f ∧ f.duration ≤ elapsedDays s f ∧ f.current < f.target ∧
        (s.contribution m c).isSome ∧ (s.ata c f.mint).isSome := by
  constructor
  · rintro ⟨s', h⟩
    obtain ⟨f, a, b, hF, hC, hb, h1, h2, -⟩ := refund_eq_ok.mp h
    exact ⟨f, hF, h1, h2, by simp [hC], by simp [hb]⟩
  · rintro ⟨f, hF, h1, h2, hC, hb⟩
    obtain ⟨a, hC⟩ := Option.isSome_iff_exists.mp hC
    obtain ⟨b, hb⟩ := Option.isSome_iff_exists.mp hb
    have fi := hinv.fundraisers m f hF
    have hm := hinv.range m f hF
    have hc := (hinv.contributionRange m c a hC).1
    have hcl : f.claimed = false := by
      cases hcf : f.claimed
      · rfl
      · have := fi.claimedMet hcf; omega
    have hac : a ≤ f.current := (fi.current hcl) ▸ le_contributed hc hC
    have hopen : f.openContributions ≠ 0 := by
      have := open_le_openCount (W := W) hc hC; rw [← fi.openCount] at this; omega
    have hbk := fi.backed hcl
    have htot := ata_vault_le_total hc hm hF
    have hsup := hinv.supply f.mint
    simp only [hb, Option.getD_some] at htot
    exact ⟨_, refund_eq_ok.mpr ⟨f, a, b, hF, hC, hb, h1, h2, hac, hopen, by omega, by omega, rfl⟩⟩

/-- **A refund pays the contributor exactly their contribution, and moves nothing else.** A
successful `refund` moves exactly the contribution's amount from the vault into the
contributor's ATA, takes it off `current`, and closes the contribution. `refund` takes no
signer: anyone can send it, and the tokens still go to the contributor. No other ATA, fundraiser
or contribution changes. -/
theorem refund_pays {s s' : State} {c m : Wallet} (h : refund s c m = .ok s') :
    ∃ f a, s.fundraiser m = some f ∧ s.contribution m c = some a ∧ a ≤ f.vault ∧
      s'.ata c f.mint = some ((s.ata c f.mint).getD 0 + a) ∧
      s'.fundraiser m = some { f with
        current := f.current - a, openContributions := f.openContributions - 1,
        vault := f.vault - a } ∧
      s'.contribution m c = none ∧
      (∀ w mt, ¬ (w = c ∧ mt = f.mint) → s'.ata w mt = s.ata w mt) ∧
      (∀ m', m' ≠ m → s'.fundraiser m' = s.fundraiser m') ∧
      (∀ m' c', ¬ (m' = m ∧ c' = c) → s'.contribution m' c' = s.contribution m' c') := by
  obtain ⟨f, a, b, hF, hC, hb, -, -, -, -, hav, -, rfl⟩ := refund_eq_ok.mp h
  refine ⟨f, a, hF, hC, hav, by simp [hb], by simp, by simp, ?_, ?_, ?_⟩
  · intro w mt hne; simp [hne]
  · intro m' hm; simp [hm]
  · intro m' c' hne; simp [hne]

/-- **A claim needs the maker and the target.** A successful `check_contributions` was signed by
the fundraiser's maker, on an unclaimed fundraiser whose `current` had reached its target. It
marks the fundraiser claimed and pays the whole vault into the maker's ATA. -/
theorem claim_requires_target {s s' : State} {signer m : Wallet}
    (h : checkContributions s signer m = .ok s') :
    ∃ f, s.fundraiser m = some f ∧ signer = m ∧ f.claimed = false ∧ f.target ≤ f.current ∧
      s'.fundraiser m = some { f with claimed := true, vault := 0 } ∧
      s'.ata m f.mint = some ((s.ata m f.mint).getD 0 + f.vault) := by
  obtain ⟨f, hF, hs, hcl, ht, -, rfl⟩ := checkContributions_eq_ok.mp h
  exact ⟨f, hF, hs, hcl, ht, by simp, by simp⟩

/-- **When a claim succeeds.** On a reachable state, `check_contributions` succeeds exactly when
the maker signs for their unclaimed fundraiser whose `current` has reached its target. Paying the
vault into the maker's ATA can never overflow it. -/
theorem claim_succeeds_iff {W : Nat} {s : State} (hinv : Inv W s) {signer m : Wallet} :
    (∃ s', checkContributions s signer m = .ok s') ↔
      ∃ f, s.fundraiser m = some f ∧ signer = m ∧ f.claimed = false ∧ f.target ≤ f.current := by
  constructor
  · rintro ⟨s', h⟩
    obtain ⟨f, hF, hs, hcl, ht, -⟩ := checkContributions_eq_ok.mp h
    exact ⟨f, hF, hs, hcl, ht⟩
  · rintro ⟨f, hF, hs, hcl, ht⟩
    have hm := hinv.range m f hF
    have htot := ata_vault_le_total hm hm hF
    have hsup := hinv.supply f.mint
    exact ⟨_, checkContributions_eq_ok.mpr ⟨f, hF, hs, hcl, ht, by omega, rfl⟩⟩

/-- **Contributions only inside the window.** A successful `contribute` went to an unclaimed
fundraiser before `duration` days had passed. It moves exactly `amount` from the contributor's
ATA into the vault, and adds `amount` to both `current` and the contribution. -/
theorem contribute_window {s s' : State} {c m : Wallet} {amount : Nat}
    (h : contribute s c m amount = .ok s') :
    ∃ f b, s.fundraiser m = some f ∧ f.claimed = false ∧ elapsedDays s f < f.duration ∧
      oneMajorUnit s f.mint ≤ amount ∧
      s.ata c f.mint = some b ∧ amount ≤ b ∧ s'.ata c f.mint = some (b - amount) ∧
      s'.contribution m c = some ((s.contribution m c).getD 0 + amount) ∧
      ∃ f', s'.fundraiser m = some f' ∧ f'.claimed = false ∧ f'.current = f.current + amount ∧
        f'.vault = f.vault + amount := by
  obtain ⟨f, b, hF, hb, hu, hcl, hel, hle, rfl⟩ := contribute_eq_ok h
  refine ⟨f, b, hF, hcl, hel, hu, hb, hle, by simp, by simp, ?_⟩
  simp only [setContribution_fundraiser, setFundraiser_fundraiser, ite_true, Option.some.injEq,
    exists_eq_left']
  exact ⟨hcl, trivial, trivial⟩

/-- **A fundraiser closes only with its books settled.** On a reachable state, a successful
`close_fundraiser` was signed by the maker of a fundraiser with `open_contributions = 0`, so no
contribution to it exists, before or after. If unclaimed, it had ended below its target with
`current = 0`. The whole vault goes to the maker's ATA and the fundraiser closes. -/
theorem close_requires {W : Nat} {s s' : State} (hinv : Inv W s) {signer m : Wallet}
    (h : closeFundraiser s signer m = .ok s') :
    ∃ f, s.fundraiser m = some f ∧ signer = m ∧ f.openContributions = 0 ∧
      (∀ c, s.contribution m c = none) ∧
      (f.claimed = false → f.duration ≤ elapsedDays s f ∧ f.current < f.target ∧ f.current = 0) ∧
      s'.fundraiser m = none ∧ (∀ c, s'.contribution m c = none) ∧
      s'.ata m f.mint = some ((s.ata m f.mint).getD 0 + f.vault) := by
  obtain ⟨f, hF, hs, hopen, hun, -, rfl⟩ := closeFundraiser_eq_ok h
  have fi := hinv.fundraisers m f hF
  have hnone : ∀ c, s.contribution m c = none := by
    intro c
    cases hC : s.contribution m c with
    | none => rfl
    | some a =>
      have hc := (hinv.contributionRange m c a hC).1
      rw [openCount_eq_zero (fi.openCount.symm.trans hopen) hc] at hC; cases hC
  exact ⟨f, hF, hs, hopen, hnone, hun, by simp, fun c => by simp [hnone c], by simp⟩

/-- **No refund once the target is met.** While a fundraiser's `current` is at least its target,
every `refund` against it fails. -/
theorem no_refund_after_target {s : State} {c m : Wallet} {f : Fundraiser}
    (hF : s.fundraiser m = some f) (ht : f.target ≤ f.current) :
    ∀ s', refund s c m ≠ .ok s' := by
  intro s' h
  obtain ⟨f', a, b, hF', -, -, -, hlt, -⟩ := refund_eq_ok.mp h
  rw [hF] at hF'; cases hF'
  omega

/-- **Once the target is met, only the maker's claim moves the vault.** Take an unclaimed
fundraiser whose `current` has reached its target. Every step either is the maker's own
`check_contributions`, or leaves the fundraiser unclaimed, still at or above its target, with a
vault that has not shrunk. So if the maker never claims, the contributed tokens stay in the
vault: no refund, close or anything else takes them out. -/
theorem met_target_only_claim_moves {W : Nat} {s s' : State} (h : Step W s s') {m : Wallet}
    {f : Fundraiser} (hF : s.fundraiser m = some f) (hcl : f.claimed = false)
    (ht : f.target ≤ f.current) :
    checkContributions s m m = .ok s' ∨
      ∃ f', s'.fundraiser m = some f' ∧ f'.claimed = false ∧ f'.target ≤ f'.current ∧
        f.vault ≤ f'.vault := by
  have same : s'.fundraiser m = s.fundraiser m → checkContributions s m m = .ok s' ∨
      ∃ f', s'.fundraiser m = some f' ∧ f'.claimed = false ∧ f'.target ≤ f'.current ∧
        f.vault ≤ f'.vault := fun e => .inr ⟨f, by rw [e, hF], hcl, ht, Nat.le_refl _⟩
  cases h with
  | initializeFundraiser maker mt amount duration hw h =>
    obtain ⟨hF', -, rfl⟩ := initializeFundraiser_eq_ok h
    by_cases hm : m = maker
    · subst hm; rw [hF] at hF'; cases hF'
    · exact same (by simp [hm])
  | contribute c m' amount hc h =>
    obtain ⟨f', b, hF', -, -, -, -, -, rfl⟩ := contribute_eq_ok h
    by_cases hm : m = m'
    · subst hm; rw [hF] at hF'; cases hF'
      refine .inr ?_
      simp only [setContribution_fundraiser, setFundraiser_fundraiser, ite_true,
        Option.some.injEq, exists_eq_left']
      exact ⟨hcl, by omega, by omega⟩
    · exact same (by simp [hm])
  | checkContributions signer m' h =>
    obtain ⟨f', hF', hs, -, -, -, rfl⟩ := checkContributions_eq_ok.mp h
    by_cases hm : m = m'
    · subst hm; subst hs; exact .inl h
    · exact same (by simp [hm])
  | refund c m' h =>
    obtain ⟨f', a, b, hF', -, -, -, hlt, -, -, -, -, rfl⟩ := refund_eq_ok.mp h
    by_cases hm : m = m'
    · subst hm; rw [hF] at hF'; cases hF'; omega
    · exact same (by simp [hm])
  | closeFundraiser signer m' h =>
    obtain ⟨f', hF', -, -, hun, -, rfl⟩ := closeFundraiser_eq_ok h
    by_cases hm : m = m'
    · subst hm; rw [hF] at hF'; cases hF'; have := (hun hcl).2.1; omega
    · exact same (by simp [hm])
  | closeContribution c m' h =>
    obtain ⟨f', a, hF', hcl', -, -, rfl⟩ := closeContribution_eq_ok h
    by_cases hm : m = m'
    · subst hm; rw [hF] at hF'; cases hF'; rw [hcl] at hcl'; cases hcl'
    · exact same (by simp [hm])
  | transfer src dst mt amount hs hd h =>
    obtain ⟨-, b, c, -, -, -, rfl⟩ := transfer_eq_ok h
    exact same rfl
  | donate src m' amount hs h =>
    obtain ⟨f', b, hF', -, -, rfl⟩ := donate_eq_ok h
    by_cases hm : m = m'
    · subst hm; rw [hF] at hF'; cases hF'
      refine .inr ?_
      simp only [setFundraiser_fundraiser, ite_true, Option.some.injEq, exists_eq_left']
      exact ⟨hcl, ht, by omega⟩
    · exact same (by simp [hm])
  | createAta w mt hw h =>
    obtain ⟨-, rfl⟩ := createAta_eq_ok h
    exact same rfl
  | closeAta w mt h =>
    obtain ⟨-, rfl⟩ := closeAta_eq_ok h
    exact same rfl
  | tick t ht' => exact same rfl

end Fundraiser
