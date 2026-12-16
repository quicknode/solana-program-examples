import Escrow.Model

/-!
# When each operation succeeds

One lemma per operation: it returns `.ok s'` exactly when its checks pass, and `s'` is then the
stated update. Every later proof starts from these.
-/

namespace Escrow

@[simp] theorem setAta_ata (s : State) (w : Wallet) (m : Mint) (v : Option Nat) (w' : Wallet)
    (m' : Mint) : (setAta s w m v).ata w' m' = if w' = w ∧ m' = m then v else s.ata w' m' := rfl

@[simp] theorem setAta_offer (s : State) (w : Wallet) (m : Mint) (v : Option Nat) :
    (setAta s w m v).offer = s.offer := rfl

@[simp] theorem setOffer_offer (s : State) (w : Wallet) (i : Nat) (o : Option Offer) (w' : Wallet)
    (i' : Nat) : (setOffer s w i o).offer w' i' = if w' = w ∧ i' = i then o else s.offer w' i' := rfl

@[simp] theorem setOffer_ata (s : State) (w : Wallet) (i : Nat) (o : Option Offer) :
    (setOffer s w i o).ata = s.ata := rfl

@[simp] theorem createIfNeeded_offer (s : State) (w : Wallet) (m : Mint) :
    (createIfNeeded s w m).offer = s.offer := by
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

/-- `make_offer` succeeds exactly when the two mints differ, no offer exists at `maker` and `id`,
both amounts are non-zero, and the maker's token-A ATA holds at least `amount`. The maker's
token-B ATA then exists, `amount` has left their token-A ATA, and the vault holds it. -/
theorem makeOffer_eq_ok {s s' : State} {maker : Wallet} {id : Nat} {mintA mintB : Mint}
    {amount wanted : Nat} :
    makeOffer s maker id mintA mintB amount wanted = .ok s' ↔
      mintA ≠ mintB ∧ s.offer maker id = none ∧ 0 < amount ∧ 0 < wanted ∧ amount < u64Limit ∧
      ∃ b, s.ata maker mintA = some b ∧ amount ≤ b ∧
        s' = setOffer (setAta (createIfNeeded s maker mintB) maker mintA (some (b - amount)))
          maker id (some { mintA, mintB, wanted, vault := amount, deposited := amount }) := by
  unfold makeOffer
  by_cases hm : mintA = mintB
  · simp [hm]
  have hA' : ∀ b, (createIfNeeded s maker mintB).ata maker mintA = some b ↔ s.ata maker mintA = some b := by
    intro b; rw [createIfNeeded_ata]; simp [hm]
  cases hA : s.ata maker mintA with
  | none => simp [hm]
  | some bA =>
  cases hO : s.offer maker id with
  | some o => simp [hm, hO]
  | none =>
  by_cases hz : 0 < amount ∧ 0 < wanted
  · cases hd : debit (createIfNeeded s maker mintB) maker mintA amount with
    | error e =>
      simp only [hm, hO, hz, createIfNeeded_offer, hd, ite_false, not_true_eq_false, reduceCtorEq,
        false_iff, ne_eq, not_false_eq_true, true_and, not_and, not_exists]
      intro _ b hb hle _
      have := debit_eq_ok.mpr ⟨b, (hA' b).mpr (hA ▸ hb), hle, rfl⟩
      rw [hd] at this; cases this
    | ok s1 =>
      obtain ⟨b, hb, hle, rfl⟩ := debit_eq_ok.mp hd
      rw [hA', hA] at hb; cases hb
      by_cases hl : amount < u64Limit
      · simp [hm, hO, hz, hd, hl, hle, eq_comm]
      · simp [hm, hO, hz, hd, hl]
  · simp only [hm, hO, hz, createIfNeeded_offer, ite_false, ite_true, not_false_eq_true,
      reduceCtorEq, false_iff, ne_eq, true_and, not_and]
    intro h1 h2; exact absurd ⟨h1, h2⟩ hz

/-- `take_offer` succeeds on an offer whose two mints differ exactly when: the offer exists, the
taker is not the maker, the vault holds at least `minimumOut`, the offer wants at most
`maximumIn`, both token-B ATAs exist, and the taker holds the token B the offer wants. (The two
`u64` bounds are about the destinations; `take_never_overflows` shows they always hold.) The
taker's token B then goes to the maker, the whole vault goes to the taker, and the offer closes. -/
theorem takeOffer_eq_ok {s s' : State} {taker maker : Wallet} {id minimumOut maximumIn : Nat}
    {o : Offer} (hO : s.offer maker id = some o) (hmint : o.mintA ≠ o.mintB) :
    takeOffer s taker maker id minimumOut maximumIn = .ok s' ↔
      taker ≠ maker ∧ minimumOut ≤ o.vault ∧ o.wanted ≤ maximumIn ∧
      ∃ bt bm, s.ata taker o.mintB = some bt ∧ s.ata maker o.mintB = some bm ∧ o.wanted ≤ bt ∧
        bm + o.wanted < u64Limit ∧ (s.ata taker o.mintA).getD 0 + o.vault < u64Limit ∧
        s' = setOffer (setAta (setAta (setAta (createIfNeeded s taker o.mintA)
          taker o.mintB (some (bt - o.wanted))) maker o.mintB (some (bm + o.wanted)))
          taker o.mintA (some ((s.ata taker o.mintA).getD 0 + o.vault))) maker id none := by
  unfold takeOffer
  simp only [hO]
  by_cases htm : taker = maker
  · simp [htm]
  have hc : ∀ w m, m ≠ o.mintA → (createIfNeeded s taker o.mintA).ata w m = s.ata w m := by
    intro w m hm; rw [createIfNeeded_ata]; simp [hm]
  have hcA : (createIfNeeded s taker o.mintA).ata taker o.mintA = some ((s.ata taker o.mintA).getD 0) := by
    rw [createIfNeeded_ata]; simp
  have hmint' : o.mintB ≠ o.mintA := Ne.symm hmint
  rw [hc _ _ hmint', hc _ _ hmint']
  cases hT : s.ata taker o.mintB with
  | none => simp [htm]
  | some bt =>
  cases hM : s.ata maker o.mintB with
  | none => simp [htm]
  | some bm =>
  by_cases hterms : minimumOut ≤ o.vault ∧ o.wanted ≤ maximumIn
  · simp only [htm, hterms, not_true_eq_false, ite_false, ne_eq, not_false_eq_true, true_and]
    simp only [debit, hc _ _ hmint', hT]
    by_cases hw : o.wanted ≤ bt
    · simp only [hw, ite_true, credit, setAta_ata, Ne.symm htm, false_and, ite_false, hc _ _ hmint', hM]
      by_cases hb : bm + o.wanted < u64Limit
      · simp only [hb, ite_true, setAta_ata, hmint, and_false, ite_false, hcA]
        by_cases hv : (s.ata taker o.mintA).getD 0 + o.vault < u64Limit
        · simp only [hv, ite_true, Except.ok.injEq]
          constructor
          · intro e; exact ⟨bt, bm, rfl, rfl, hw, hb, trivial, e.symm⟩
          · rintro ⟨bt', bm', e1, e2, -, -, -, rfl⟩; cases e1; cases e2; rfl
        · simp [hv]
      · simp [hb]
    · simp only [hw, ite_false, reduceCtorEq, false_iff, not_exists, not_and, Option.some.injEq]
      intro _ e; omega
  · simp only [htm, hterms, not_false_eq_true, ite_true, ite_false, reduceCtorEq, false_iff,
      ne_eq, true_and, not_and, not_exists]
    intro h1 h2; exact absurd ⟨h1, h2⟩ hterms

/-- `cancel_offer` succeeds exactly when the offer exists, the maker signs, and the maker's
token-A ATA exists (with room for the vault, which `cancel_never_overflows` shows it always has).
The whole vault then goes back to the maker and the offer closes. -/
theorem cancelOffer_eq_ok {s s' : State} {signer maker : Wallet} {id : Nat} {o : Offer}
    (hO : s.offer maker id = some o) :
    cancelOffer s signer maker id = .ok s' ↔
      signer = maker ∧ ∃ b, s.ata maker o.mintA = some b ∧ b + o.vault < u64Limit ∧
        s' = setOffer (setAta s maker o.mintA (some (b + o.vault))) maker id none := by
  unfold cancelOffer
  simp only [hO]
  by_cases hs : signer = maker
  · cases hA : s.ata maker o.mintA with
    | none => simp [hs]
    | some b =>
      simp only [hs, ne_eq, not_true_eq_false, ite_false, credit, hA, true_and]
      by_cases hv : b + o.vault < u64Limit
      · simp [hv, eq_comm]
      · simp [hv]
  · simp [hs]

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

theorem donate_eq_ok {s s' : State} {src maker : Wallet} {id a : Nat}
    (h : donate s src maker id a = .ok s') :
    ∃ o b, s.offer maker id = some o ∧ s.ata src o.mintA = some b ∧ a ≤ b ∧
      s' = setOffer (setAta s src o.mintA (some (b - a))) maker id (some { o with vault := o.vault + a }) := by
  unfold donate at h
  cases hO : s.offer maker id with
  | none => simp [hO] at h
  | some o =>
    simp only [hO] at h
    cases hd : debit s src o.mintA a with
    | error e => rw [hd] at h; cases h
    | ok s1 =>
      rw [hd] at h
      obtain ⟨b, hb, hle, rfl⟩ := debit_eq_ok.mp hd
      by_cases hv : o.vault + a < u64Limit
      · simp only [hv, ite_true, Except.ok.injEq] at h
        exact ⟨o, b, rfl, hb, hle, h.symm⟩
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

end Escrow
