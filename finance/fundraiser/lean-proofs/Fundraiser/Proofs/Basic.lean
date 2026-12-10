import Fundraiser.Model

/-!
# When each operation succeeds

One lemma per operation: when it returns `.ok s'`, its checks passed and `s'` is the stated
update. For `refund` and `check_contributions` the lemma is an `iff`. Every later proof starts
from these.
-/

namespace Fundraiser

@[simp] theorem setAta_ata (s : State) (w : Wallet) (m : Mint) (v : Option Nat) (w' : Wallet)
    (m' : Mint) : (setAta s w m v).ata w' m' = if w' = w ∧ m' = m then v else s.ata w' m' := rfl
@[simp] theorem setAta_fundraiser (s : State) (w : Wallet) (m : Mint) (v : Option Nat) :
    (setAta s w m v).fundraiser = s.fundraiser := rfl
@[simp] theorem setAta_contribution (s : State) (w : Wallet) (m : Mint) (v : Option Nat) :
    (setAta s w m v).contribution = s.contribution := rfl
@[simp] theorem setAta_now (s : State) (w : Wallet) (m : Mint) (v : Option Nat) :
    (setAta s w m v).now = s.now := rfl
@[simp] theorem setAta_decimals (s : State) (w : Wallet) (m : Mint) (v : Option Nat) :
    (setAta s w m v).decimals = s.decimals := rfl

@[simp] theorem setFundraiser_fundraiser (s : State) (w : Wallet) (f : Option Fundraiser)
    (w' : Wallet) : (setFundraiser s w f).fundraiser w' = if w' = w then f else s.fundraiser w' := rfl
@[simp] theorem setFundraiser_ata (s : State) (w : Wallet) (f : Option Fundraiser) :
    (setFundraiser s w f).ata = s.ata := rfl
@[simp] theorem setFundraiser_contribution (s : State) (w : Wallet) (f : Option Fundraiser) :
    (setFundraiser s w f).contribution = s.contribution := rfl
@[simp] theorem setFundraiser_now (s : State) (w : Wallet) (f : Option Fundraiser) :
    (setFundraiser s w f).now = s.now := rfl
@[simp] theorem setFundraiser_decimals (s : State) (w : Wallet) (f : Option Fundraiser) :
    (setFundraiser s w f).decimals = s.decimals := rfl

@[simp] theorem setContribution_contribution (s : State) (w c : Wallet) (v : Option Nat)
    (w' c' : Wallet) : (setContribution s w c v).contribution w' c' =
      if w' = w ∧ c' = c then v else s.contribution w' c' := rfl
@[simp] theorem setContribution_ata (s : State) (w c : Wallet) (v : Option Nat) :
    (setContribution s w c v).ata = s.ata := rfl
@[simp] theorem setContribution_fundraiser (s : State) (w c : Wallet) (v : Option Nat) :
    (setContribution s w c v).fundraiser = s.fundraiser := rfl
@[simp] theorem setContribution_now (s : State) (w c : Wallet) (v : Option Nat) :
    (setContribution s w c v).now = s.now := rfl
@[simp] theorem setContribution_decimals (s : State) (w c : Wallet) (v : Option Nat) :
    (setContribution s w c v).decimals = s.decimals := rfl

@[simp] theorem tick_ata (s : State) (t : Nat) : (tick s t).ata = s.ata := rfl
@[simp] theorem tick_fundraiser (s : State) (t : Nat) : (tick s t).fundraiser = s.fundraiser := rfl
@[simp] theorem tick_contribution (s : State) (t : Nat) :
    (tick s t).contribution = s.contribution := rfl
@[simp] theorem tick_now (s : State) (t : Nat) : (tick s t).now = t := rfl

@[simp] theorem createIfNeeded_fundraiser (s : State) (w : Wallet) (m : Mint) :
    (createIfNeeded s w m).fundraiser = s.fundraiser := by
  unfold createIfNeeded; split <;> rfl
@[simp] theorem createIfNeeded_contribution (s : State) (w : Wallet) (m : Mint) :
    (createIfNeeded s w m).contribution = s.contribution := by
  unfold createIfNeeded; split <;> rfl
@[simp] theorem createIfNeeded_now (s : State) (w : Wallet) (m : Mint) :
    (createIfNeeded s w m).now = s.now := by
  unfold createIfNeeded; split <;> rfl

theorem createIfNeeded_ata (s : State) (w : Wallet) (m : Mint) (w' : Wallet) (m' : Mint) :
    (createIfNeeded s w m).ata w' m' =
      if w' = w ∧ m' = m then some ((s.ata w m).getD 0) else s.ata w' m' := by
  unfold createIfNeeded
  split
  · rename_i h; simp [h]
  · rename_i b h
    by_cases hw : w' = w ∧ m' = m
    · obtain ⟨rfl, rfl⟩ := hw; simp [h]
    · simp [hw]

@[simp] theorem createIfNeeded_ata_self (s : State) (w : Wallet) (m : Mint) :
    (createIfNeeded s w m).ata w m = some ((s.ata w m).getD 0) := by
  rw [createIfNeeded_ata]; simp

/-- Creating an ATA and then setting it is just setting it. -/
@[simp] theorem setAta_createIfNeeded (s : State) (w : Wallet) (m : Mint) (v : Option Nat) :
    setAta (createIfNeeded s w m) w m v = setAta s w m v := by
  unfold createIfNeeded; split
  · simp only [setAta]; congr 1; funext w' m'; split <;> rfl
  · rfl

theorem debit_eq_ok {s s' : State} {w : Wallet} {m : Mint} {a : Nat} :
    debit s w m a = .ok s' ↔ ∃ b, s.ata w m = some b ∧ a ≤ b ∧ s' = setAta s w m (some (b - a)) := by
  unfold debit
  cases h : s.ata w m with
  | none => simp
  | some b =>
    by_cases ha : a ≤ b
    · simp [ha, eq_comm]
    · simp only [ha, ite_false, reduceCtorEq, Option.some.injEq, false_iff, not_exists, not_and]
      intro _ e; omega

theorem credit_eq_ok {s s' : State} {w : Wallet} {m : Mint} {a : Nat} :
    credit s w m a = .ok s' ↔
      ∃ b, s.ata w m = some b ∧ b + a < u64Limit ∧ s' = setAta s w m (some (b + a)) := by
  unfold credit
  cases h : s.ata w m with
  | none => simp
  | some b =>
    by_cases ha : b + a < u64Limit
    · simp [ha, eq_comm]
    · simp only [ha, ite_false, reduceCtorEq, Option.some.injEq, false_iff, not_exists, not_and]
      intro _ e; subst e; omega

/-- A successful `initialize_fundraiser` found no fundraiser at `maker`, a target of at least
three major units, and creates an empty, unclaimed fundraiser that starts now. -/
theorem initializeFundraiser_eq_ok {s s' : State} {maker : Wallet} {mint : Mint}
    {amount duration : Nat} (h : initializeFundraiser s maker mint amount duration = .ok s') :
    s.fundraiser maker = none ∧ minAmountToRaise * oneMajorUnit s mint ≤ amount ∧
      s' = setFundraiser s maker (some
        { mint, target := amount, current := 0, start := s.now, duration, claimed := false,
          openContributions := 0, vault := 0 }) := by
  unfold initializeFundraiser at h
  split at h
  · cases h
  rename_i hF
  split at h
  · cases h
  split at h
  · cases h
  split at h
  · cases h
  rename_i h3
  cases h
  exact ⟨hF, Decidable.not_not.mp h3, rfl⟩

/-- A successful `contribute` found an unclaimed fundraiser inside its window, a contribution
of at least one major unit, and the contributor's ATA holding it. It moves `amount` from that ATA
into the vault, and adds it to the fundraiser's `current` and to the contribution. -/
theorem contribute_eq_ok {s s' : State} {c m : Wallet} {amount : Nat}
    (h : contribute s c m amount = .ok s') :
    ∃ f b, s.fundraiser m = some f ∧ s.ata c f.mint = some b ∧ oneMajorUnit s f.mint ≤ amount ∧
      f.claimed = false ∧ elapsedDays s f < f.duration ∧ amount ≤ b ∧
      s' = setContribution (setFundraiser (setAta s c f.mint (some (b - amount))) m
        (some { f with
          current := f.current + amount,
          openContributions := openedAfter f.openContributions (s.contribution m c),
          vault := f.vault + amount })) m c (some ((s.contribution m c).getD 0 + amount)) := by
  unfold contribute at h
  dsimp only at h
  split at h
  · cases h
  rename_i f hF
  split at h
  · cases h
  rename_i b0 hb0
  split at h
  · cases h
  split at h
  · cases h
  rename_i h2
  split at h
  · cases h
  rename_i h3
  split at h
  · cases h
  rename_i h4
  split at h
  · cases h
  split at h
  · cases h
  split at h
  · cases h
  split at h
  · cases h
  rename_i s1 hd
  split at h
  · cases h
  obtain ⟨b, hb, hle, rfl⟩ := debit_eq_ok.mp hd
  cases h
  refine ⟨f, b, hF, hb, Decidable.not_not.mp h2, by simpa using h3, Decidable.not_not.mp h4, hle, rfl⟩

/-- A successful `check_contributions` was signed by the maker of an unclaimed fundraiser whose
`current` has reached its target. It marks the fundraiser claimed and pays the whole vault into
the maker's ATA, creating that ATA if needed. -/
theorem checkContributions_eq_ok {s s' : State} {signer maker : Wallet} :
    checkContributions s signer maker = .ok s' ↔
      ∃ f, s.fundraiser maker = some f ∧ signer = maker ∧ f.claimed = false ∧
        f.target ≤ f.current ∧ (s.ata maker f.mint).getD 0 + f.vault < u64Limit ∧
        s' = setFundraiser (setAta s maker f.mint (some ((s.ata maker f.mint).getD 0 + f.vault)))
          maker (some { f with claimed := true, vault := 0 }) := by
  unfold checkContributions
  cases hF : s.fundraiser maker with
  | none => simp
  | some f =>
  simp only [Option.some.injEq, exists_eq_left']
  by_cases hs : signer ≠ maker
  · simp [hs]
  have hs := Decidable.not_not.mp hs
  subst hs
  by_cases hc : f.claimed = true
  · simp [hc]
  by_cases ht : ¬ f.target ≤ f.current
  · simp [hc, ht]
  have ht := Decidable.not_not.mp ht
  by_cases hv : (s.ata signer f.mint).getD 0 + f.vault < u64Limit
  · simp [hc, ht, credit, hv]
    constructor
    · intro e; exact e.symm
    · intro e; exact e.symm
  · simp [hc, ht, credit, hv]

/-- A successful `refund` found an ended fundraiser below its target, the contribution and the
contributor's ATA. It moves the contribution's amount from the vault to that ATA, takes it off the
fundraiser's `current`, and closes the contribution. -/
theorem refund_eq_ok {s s' : State} {c m : Wallet} :
    refund s c m = .ok s' ↔
      ∃ f a b, s.fundraiser m = some f ∧ s.contribution m c = some a ∧ s.ata c f.mint = some b ∧
        f.duration ≤ elapsedDays s f ∧ f.current < f.target ∧ a ≤ f.current ∧
        f.openContributions ≠ 0 ∧ a ≤ f.vault ∧ b + a < u64Limit ∧
        s' = setContribution (setFundraiser (setAta s c f.mint (some (b + a))) m
          (some { f with
            current := f.current - a, openContributions := f.openContributions - 1,
            vault := f.vault - a })) m c none := by
  unfold refund
  cases hF : s.fundraiser m with
  | none => simp
  | some f =>
  cases hC : s.contribution m c with
  | none => simp
  | some a =>
  cases hA : s.ata c f.mint with
  | none => simp [hA]
  | some b =>
  by_cases h1 : f.duration ≤ elapsedDays s f
  · by_cases h2 : f.current < f.target
    · by_cases h3 : a ≤ f.current
      · by_cases h4 : f.openContributions = 0
        · simp [hA, h1, h2, h3, h4]
        · by_cases h5 : a ≤ f.vault
          · by_cases h6 : b + a < u64Limit
            · simp only [hA, h1, h2, h3, h4, h5, h6, credit, not_true_eq_false, ite_false,
                ite_true, Option.some.injEq, Except.ok.injEq]
              constructor
              · intro e; exact ⟨f, a, b, rfl, rfl, hA, h1, h2, h3, h4, h5, h6, e.symm⟩
              · rintro ⟨_, _, b', rfl, rfl, hb', -, -, -, -, -, -, e⟩
                rw [hA, Option.some.injEq] at hb'
                subst hb'; exact e.symm
            · simp [hA, h1, h2, h3, h4, h5, h6, credit]
          · simp [hA, h1, h2, h3, h4, h5]
      · simp [hA, h1, h2, h3]
    · simp [hA, h1, h2]
  · simp [hA, h1]

/-- A successful `close_fundraiser` was signed by the maker of a fundraiser with no open
contributions that, if unclaimed, has ended below its target with nothing left to refund. It pays
the whole vault into the maker's ATA, creating that ATA if needed, and closes the fundraiser. -/
theorem closeFundraiser_eq_ok {s s' : State} {signer maker : Wallet}
    (h : closeFundraiser s signer maker = .ok s') :
    ∃ f, s.fundraiser maker = some f ∧ signer = maker ∧ f.openContributions = 0 ∧
      (f.claimed = false → f.duration ≤ elapsedDays s f ∧ f.current < f.target ∧ f.current = 0) ∧
      (s.ata maker f.mint).getD 0 + f.vault < u64Limit ∧
      s' = setFundraiser (setAta s maker f.mint (some ((s.ata maker f.mint).getD 0 + f.vault)))
        maker none := by
  unfold closeFundraiser at h
  split at h
  · cases h
  rename_i f hF
  split at h
  · cases h
  rename_i hs
  split at h
  · cases h
  rename_i h1
  split at h
  · cases h
  rename_i h2
  split at h
  · cases h
  rename_i h3
  split at h
  · cases h
  rename_i h4
  dsimp only at h
  split at h
  · cases h
  rename_i s1 hc
  obtain ⟨b, hb, hlt, rfl⟩ := credit_eq_ok.mp hc
  simp only [createIfNeeded_ata_self, Option.some.injEq] at hb
  subst hb
  cases h
  refine ⟨f, hF, Decidable.not_not.mp hs, Decidable.not_not.mp h4, ?_, hlt, by simp⟩
  intro hc
  refine ⟨?_, ?_, ?_⟩
  · exact Decidable.not_not.mp (fun h => h1 ⟨hc, h⟩)
  · exact Decidable.not_not.mp (fun h => h2 ⟨hc, h⟩)
  · exact Decidable.not_not.mp (fun h => h3 ⟨hc, h⟩)

/-- A successful `close_contribution` found a claimed fundraiser and the contribution. It closes
the contribution and counts one fewer open. -/
theorem closeContribution_eq_ok {s s' : State} {c m : Wallet}
    (h : closeContribution s c m = .ok s') :
    ∃ f a, s.fundraiser m = some f ∧ f.claimed = true ∧ s.contribution m c = some a ∧
      f.openContributions ≠ 0 ∧
      s' = setContribution (setFundraiser s m
        (some { f with openContributions := f.openContributions - 1 })) m c none := by
  unfold closeContribution at h
  split at h
  · cases h
  rename_i f hF
  split at h
  · cases h
  rename_i h1
  split at h
  · cases h
  rename_i a hC
  split at h
  · cases h
  rename_i h2
  cases h
  exact ⟨f, a, hF, by simpa using h1, hC, h2, rfl⟩

theorem transfer_eq_ok {s s' : State} {src dst : Wallet} {m : Mint} {a : Nat}
    (h : transfer s src dst m a = .ok s') :
    src ≠ dst ∧ ∃ b c, s.ata src m = some b ∧ a ≤ b ∧ s.ata dst m = some c ∧
      s' = setAta (setAta s src m (some (b - a))) dst m (some (c + a)) := by
  unfold transfer at h
  by_cases hsd : src = dst
  · simp [hsd] at h
  simp only [hsd, ite_false] at h
  cases hd : debit s src m a with
  | error e => rw [hd] at h; cases h
  | ok s1 =>
    rw [hd] at h
    obtain ⟨b, hb, hle, rfl⟩ := debit_eq_ok.mp hd
    obtain ⟨c, hc, -, rfl⟩ := credit_eq_ok.mp h
    simp only [setAta_ata, Ne.symm hsd, false_and, ite_false] at hc
    exact ⟨hsd, b, c, hb, hle, hc, rfl⟩

theorem donate_eq_ok {s s' : State} {src maker : Wallet} {a : Nat}
    (h : donate s src maker a = .ok s') :
    ∃ f b, s.fundraiser maker = some f ∧ s.ata src f.mint = some b ∧ a ≤ b ∧
      s' = setFundraiser (setAta s src f.mint (some (b - a))) maker (some { f with vault := f.vault + a }) := by
  unfold donate at h
  cases hF : s.fundraiser maker with
  | none => simp [hF] at h
  | some f =>
    simp only [hF] at h
    cases hd : debit s src f.mint a with
    | error e => rw [hd] at h; cases h
    | ok s1 =>
      rw [hd] at h
      obtain ⟨b, hb, hle, rfl⟩ := debit_eq_ok.mp hd
      by_cases hv : f.vault + a < u64Limit
      · simp only [hv, ite_true, Except.ok.injEq] at h
        exact ⟨f, b, rfl, hb, hle, h.symm⟩
      · simp [hv] at h

theorem createAta_eq_ok {s s' : State} {w : Wallet} {m : Mint} (h : createAta s w m = .ok s') :
    s.ata w m = none ∧ s' = setAta s w m (some 0) := by
  unfold createAta at h
  cases hA : s.ata w m with
  | none => simp only [hA, Except.ok.injEq] at h; exact ⟨rfl, h.symm⟩
  | some _ => simp [hA] at h

theorem closeAta_eq_ok {s s' : State} {w : Wallet} {m : Mint} (h : closeAta s w m = .ok s') :
    s.ata w m = some 0 ∧ s' = setAta s w m none := by
  unfold closeAta at h
  split at h
  · rename_i hA; simp only [Except.ok.injEq] at h; exact ⟨hA, h.symm⟩
  · cases h

end Fundraiser
