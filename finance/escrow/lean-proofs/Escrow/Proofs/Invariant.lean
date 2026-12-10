import Escrow.Proofs.Total

/-!
# Every run conserves each mint and keeps every offer backed

`Inv` is what holds in every reachable state: open offers are well formed, each vault still holds
at least what its maker deposited, and each mint's total fits in a `u64`. `step_total` shows no
step creates or destroys a token, and `reachable_inv` that `Inv` holds after any run.
-/

namespace Escrow

/-- A run starts with no open offers and with every mint's total in a `u64`, as the token
program guarantees: a mint's supply is a `u64`, and the total is part of it. -/
structure Init (W I : Nat) (s : State) : Prop where
  noOffers : ∀ w i, s.offer w i = none
  supply : ∀ m, total W I s m < u64Limit

structure Inv (W I : Nat) (s : State) : Prop where
  /-- Offers exist only at wallets and ids the run uses. -/
  range : ∀ w i o, s.offer w i = some o → w < W ∧ i < I
  /-- An open offer trades two different mints and wants some token B. -/
  mints : ∀ w i o, s.offer w i = some o → o.mintA ≠ o.mintB ∧ 0 < o.wanted
  /-- An open offer's vault holds at least the non-zero amount its maker deposited. -/
  backed : ∀ w i o, s.offer w i = some o → 0 < o.deposited ∧ o.deposited ≤ o.vault
  supply : ∀ m, total W I s m < u64Limit

theorem Init.inv {W I : Nat} {s : State} (h : Init W I s) : Inv W I s where
  range w i o ho := by simp [h.noOffers w i] at ho
  mints w i o ho := by simp [h.noOffers w i] at ho
  backed w i o ho := by simp [h.noOffers w i] at ho
  supply := h.supply

/-- No step creates or destroys a token of any mint. -/
theorem step_total {W I : Nat} {s s' : State} (hinv : Inv W I s) (h : Step W I s s') (m : Mint) :
    total W I s' m = total W I s m := by
  cases h with
  | make maker id mintA mintB amount wanted hw hi h =>
    obtain ⟨hne, hO, -, -, -, b, hb, hle, rfl⟩ := makeOffer_eq_ok.mp h
    have h1 := total_createIfNeeded (W := W) (I := I) s maker mintB m
    have h2 := total_setAta (I := I) (s := createIfNeeded s maker mintB) (w := maker) (m := mintA)
      (some (b - amount)) m hw
    have h3 := total_setOffer (s := setAta (createIfNeeded s maker mintB) maker mintA (some (b - amount)))
      (some { mintA, mintB, wanted, vault := amount, deposited := amount }) m hw hi
    have hA : (createIfNeeded s maker mintB).ata maker mintA = some b := by
      rw [createIfNeeded_ata]; simp [hne, hb]
    simp only [hA, setAta_offer, createIfNeeded_offer, hO, vaultOf_none, vaultOf_some,
      Option.getD_some] at h1 h2 h3
    by_cases hm : m = mintA
    · subst hm; simp at h2 h3; omega
    · simp [hm, Ne.symm hm] at h2 h3; omega
  | take taker maker id minimumOut maximumIn ht hw h =>
    have hO : ∃ o, s.offer maker id = some o := by
      unfold takeOffer at h; split at h
      · cases h
      · exact ⟨_, by assumption⟩
    obtain ⟨o, hO⟩ := hO
    obtain ⟨hmint, -⟩ := hinv.mints _ _ _ hO
    obtain ⟨-, hi⟩ := hinv.range _ _ _ hO
    obtain ⟨htm, -, -, bt, bm, hT, hM, hwle, -, -, rfl⟩ := (takeOffer_eq_ok hO hmint).mp h
    have hBA : o.mintB ≠ o.mintA := Ne.symm hmint
    let ba := (s.ata taker o.mintA).getD 0
    let s0 := createIfNeeded s taker o.mintA
    let s1 := setAta s0 taker o.mintB (some (bt - o.wanted))
    let s2 := setAta s1 maker o.mintB (some (bm + o.wanted))
    let s3 := setAta s2 taker o.mintA (some (ba + o.vault))
    have h0 := total_createIfNeeded (W := W) (I := I) s taker o.mintA m
    have h1 := total_setAta (I := I) (s := s0) (w := taker) (m := o.mintB) (some (bt - o.wanted)) m ht
    have h2 := total_setAta (I := I) (s := s1) (w := maker) (m := o.mintB) (some (bm + o.wanted)) m hw
    have h3 := total_setAta (I := I) (s := s2) (w := taker) (m := o.mintA) (some (ba + o.vault)) m ht
    have h4 := total_setOffer (s := s3) none m hw hi
    have e0 : s0.ata taker o.mintB = some bt := by
      simp only [s0]; rw [createIfNeeded_ata]; simp [hBA, hT]
    have e1 : s1.ata maker o.mintB = some bm := by
      simp only [s1, setAta_ata, Ne.symm htm, false_and, ite_false, s0]
      rw [createIfNeeded_ata]; simp [hBA, hM]
    have e2 : s2.ata taker o.mintA = some ba := by
      simp only [s2, s1, setAta_ata, hmint, and_false, ite_false, s0]
      rw [createIfNeeded_ata]; simp [ba]
    have e3 : s3.offer maker id = some o := by simp [s3, s2, s1, s0, hO]
    simp only [e0, e1, e2, e3, Option.getD_some, vaultOf_none, vaultOf_some] at h0 h1 h2 h3 h4
    simp only [s3, s2, s1, s0, ba] at h0 h1 h2 h3 h4 ⊢
    by_cases hA : m = o.mintA
    · subst hA; simp [hmint] at h1 h2 h3 h4; omega
    · by_cases hB : m = o.mintB
      · subst hB; simp [hBA, hmint] at h1 h2 h3 h4; omega
      · simp [hA, hB, Ne.symm hA] at h1 h2 h3 h4; omega
  | cancel signer maker id h =>
    have hO : ∃ o, s.offer maker id = some o := by
      unfold cancelOffer at h; split at h
      · cases h
      · exact ⟨_, by assumption⟩
    obtain ⟨o, hO⟩ := hO
    obtain ⟨hw, hi⟩ := hinv.range _ _ _ hO
    obtain ⟨-, b, hb, -, rfl⟩ := (cancelOffer_eq_ok hO).mp h
    have h1 := total_setAta (I := I) (s := s) (w := maker) (m := o.mintA) (some (b + o.vault)) m hw
    have h2 := total_setOffer (s := setAta s maker o.mintA (some (b + o.vault))) none m hw hi
    simp only [hb, setAta_offer, hO, Option.getD_some, vaultOf_none, vaultOf_some] at h1 h2
    by_cases hA : m = o.mintA
    · subst hA; simp at h1 h2; omega
    · simp [hA, Ne.symm hA] at h1 h2; omega
  | transfer src dst mt amount hs hd h =>
    obtain ⟨hne, b, c, hb, hle, hc, rfl⟩ := transfer_eq_ok h
    have h1 := total_setAta (I := I) (s := s) (w := src) (m := mt) (some (b - amount)) m hs
    have h2 := total_setAta (I := I) (s := setAta s src mt (some (b - amount))) (w := dst) (m := mt)
      (some (c + amount)) m hd
    simp only [hb, setAta_ata, Ne.symm hne, false_and, ite_false, hc, Option.getD_some] at h1 h2
    by_cases hm : m = mt
    · subst hm; simp at h1 h2; omega
    · simp [hm] at h1 h2; omega
  | donate src maker id amount hs h =>
    obtain ⟨o, b, hO, hb, hle, rfl⟩ := donate_eq_ok h
    obtain ⟨hw, hi⟩ := hinv.range _ _ _ hO
    have h1 := total_setAta (I := I) (s := s) (w := src) (m := o.mintA) (some (b - amount)) m hs
    have h2 := total_setOffer (s := setAta s src o.mintA (some (b - amount)))
      (some { o with vault := o.vault + amount }) m hw hi
    simp only [hb, setAta_offer, hO, Option.getD_some, vaultOf_some] at h1 h2
    by_cases hA : m = o.mintA
    · subst hA; simp at h1 h2; omega
    · simp [hA, Ne.symm hA] at h1 h2; omega
  | createAta w mt hw h =>
    obtain ⟨hA, rfl⟩ := createAta_eq_ok h
    exact total_setAta_same (by simp [hA]) m
  | closeAta w mt h =>
    obtain ⟨hA, rfl⟩ := closeAta_eq_ok h
    exact total_setAta_same (by simp [hA]) m

/-- A step leaves every offer it does not create either as it was, apart from a vault that only
grows, or closed. -/
theorem step_offer {W I : Nat} {s s' : State} (hinv : Inv W I s) (h : Step W I s s') (w : Wallet)
    (i : Nat) :
    s'.offer w i = s.offer w i ∨ s'.offer w i = none ∨
    (s.offer w i = none ∧ w < W ∧ i < I ∧ ∃ mintA mintB wanted amount, s'.offer w i =
      some { mintA, mintB, wanted, vault := amount, deposited := amount } ∧ mintA ≠ mintB ∧
      0 < wanted ∧ 0 < amount) ∨
    (∃ o a, s.offer w i = some o ∧ s'.offer w i = some { o with vault := o.vault + a }) := by
  cases h with
  | make maker id mintA mintB amount wanted hw hi h =>
    obtain ⟨hne, hO, ha, hwt, -, b, -, -, rfl⟩ := makeOffer_eq_ok.mp h
    by_cases he : w = maker ∧ i = id
    · obtain ⟨rfl, rfl⟩ := he
      exact .inr (.inr (.inl ⟨hO, hw, hi, mintA, mintB, wanted, amount, by simp, hne, hwt, ha⟩))
    · exact .inl (by simp [he])
  | take taker maker id minimumOut maximumIn ht hw h =>
    have hO : ∃ o, s.offer maker id = some o := by
      unfold takeOffer at h; split at h
      · cases h
      · exact ⟨_, by assumption⟩
    obtain ⟨o, hO⟩ := hO
    obtain ⟨hmint, -⟩ := hinv.mints _ _ _ hO
    obtain ⟨-, -, -, bt, bm, -, -, -, -, -, rfl⟩ := (takeOffer_eq_ok hO hmint).mp h
    by_cases he : w = maker ∧ i = id
    · exact .inr (.inl (by simp [he]))
    · exact .inl (by simp [he])
  | cancel signer maker id h =>
    have hO : ∃ o, s.offer maker id = some o := by
      unfold cancelOffer at h; split at h
      · cases h
      · exact ⟨_, by assumption⟩
    obtain ⟨o, hO⟩ := hO
    obtain ⟨-, b, -, -, rfl⟩ := (cancelOffer_eq_ok hO).mp h
    by_cases he : w = maker ∧ i = id
    · exact .inr (.inl (by simp [he]))
    · exact .inl (by simp [he])
  | transfer src dst mt amount hs hd h =>
    obtain ⟨-, -, -, -, -, -, -, rfl⟩ := transfer_eq_ok h; exact .inl rfl
  | donate src maker id amount hs h =>
    obtain ⟨o, b, hO, -, -, rfl⟩ := donate_eq_ok h
    by_cases he : w = maker ∧ i = id
    · obtain ⟨rfl, rfl⟩ := he
      exact .inr (.inr (.inr ⟨o, amount, hO, by simp⟩))
    · exact .inl (by simp [he])
  | createAta w' mt hw h => obtain ⟨-, rfl⟩ := createAta_eq_ok h; exact .inl rfl
  | closeAta w' mt h => obtain ⟨-, rfl⟩ := closeAta_eq_ok h; exact .inl rfl

/-- `Inv` survives every step. -/
theorem step_inv {W I : Nat} {s s' : State} (hinv : Inv W I s) (h : Step W I s s') : Inv W I s' := by
  have key : ∀ w i o', s'.offer w i = some o' →
      (w < W ∧ i < I) ∧ (o'.mintA ≠ o'.mintB ∧ 0 < o'.wanted) ∧ (0 < o'.deposited ∧ o'.deposited ≤ o'.vault) := by
    intro w i o' ho'
    rcases step_offer hinv h w i with he | he | ⟨-, hw, hi, mA, mB, wt, a, he, hne, hwt, ha⟩ | ⟨o, a, hO, he⟩
    · rw [he] at ho'
      exact ⟨hinv.range _ _ _ ho', hinv.mints _ _ _ ho', hinv.backed _ _ _ ho'⟩
    · rw [he] at ho'; cases ho'
    · rw [he] at ho'; cases ho'
      exact ⟨⟨hw, hi⟩, ⟨hne, hwt⟩, ⟨ha, Nat.le_refl _⟩⟩
    · rw [he] at ho'; cases ho'
      obtain ⟨h1, h2⟩ := hinv.backed _ _ _ hO
      exact ⟨hinv.range _ _ _ hO, (hinv.mints _ _ _ hO :), ⟨h1, by simp only; omega⟩⟩
  exact {
    range := fun w i o' ho' => (key w i o' ho').1
    mints := fun w i o' ho' => (key w i o' ho').2.1
    backed := fun w i o' ho' => (key w i o' ho').2.2
    supply := fun m => by rw [step_total hinv h m]; exact hinv.supply m }

/-- **Every reachable state satisfies `Inv`**: after any sequence of `make_offer`,
`take_offer` and `cancel_offer` calls and token transfers, by anyone and in any order, every
open offer trades two different mints, wants some token B, and has a vault holding at least what
its maker deposited. -/
theorem reachable_inv {W I : Nat} {s₀ s : State} (h₀ : Init W I s₀) (h : Reachable W I s₀ s) :
    Inv W I s := by
  induction h with
  | init => exact h₀.inv
  | step _ hs ih => exact step_inv ih hs

/-- **No run creates or destroys a token**: every mint's total is what it was at the start. -/
theorem reachable_total {W I : Nat} {s₀ s : State} (h₀ : Init W I s₀) (h : Reachable W I s₀ s)
    (m : Mint) : total W I s m = total W I s₀ m := by
  induction h with
  | init => rfl
  | step hr hs ih => rw [step_total (reachable_inv h₀ hr) hs m, ih]

/-- Only `take_offer` or its maker's `cancel_offer` closes an open offer. -/
theorem offer_closed_by {W I : Nat} {s s' : State} (hinv : Inv W I s) (h : Step W I s s')
    {w : Wallet} {i : Nat} {o : Offer} (hO : s.offer w i = some o) (hc : s'.offer w i = none) :
    (∃ taker minimumOut maximumIn, takeOffer s taker w i minimumOut maximumIn = .ok s') ∨
      cancelOffer s w w i = .ok s' := by
  cases h with
  | make maker id mintA mintB amount wanted hw hi h =>
    obtain ⟨-, hO', -, -, -, b, -, -, rfl⟩ := makeOffer_eq_ok.mp h
    by_cases he : w = maker ∧ i = id
    · obtain ⟨rfl, rfl⟩ := he; rw [hO'] at hO; cases hO
    · simp [he, hO] at hc
  | take taker maker id minimumOut maximumIn ht hw h =>
    by_cases he : w = maker ∧ i = id
    · obtain ⟨rfl, rfl⟩ := he; exact .inl ⟨taker, minimumOut, maximumIn, h⟩
    · rcases step_offer hinv (.take taker maker id minimumOut maximumIn ht hw h) w i with
        e | e | ⟨e, -⟩ | ⟨o', a, -, e⟩
      · rw [e, hO] at hc; cases hc
      · -- only the offer at `maker` and `id` closes
        have hO' : ∃ o, s.offer maker id = some o := by
          unfold takeOffer at h; split at h
          · cases h
          · exact ⟨_, by assumption⟩
        obtain ⟨o', hO'⟩ := hO'
        obtain ⟨hmint, -⟩ := hinv.mints _ _ _ hO'
        obtain ⟨-, -, -, bt, bm, -, -, -, -, -, rfl⟩ := (takeOffer_eq_ok hO' hmint).mp h
        simp [he, hO] at hc
      · rw [hO] at e; cases e
      · rw [e] at hc; cases hc
  | cancel signer maker id h =>
    by_cases he : w = maker ∧ i = id
    · obtain ⟨rfl, rfl⟩ := he
      obtain ⟨rfl, -⟩ := (cancelOffer_eq_ok hO).mp h
      exact .inr h
    · have hO' : ∃ o, s.offer maker id = some o := by
        unfold cancelOffer at h; split at h
        · cases h
        · exact ⟨_, by assumption⟩
      obtain ⟨o', hO'⟩ := hO'
      obtain ⟨-, b, -, -, rfl⟩ := (cancelOffer_eq_ok hO').mp h
      simp [he, hO] at hc
  | transfer src dst mt amount hs hd h =>
    obtain ⟨-, b, c, -, -, -, rfl⟩ := transfer_eq_ok h; simp [hO] at hc
  | donate src maker id amount hs h =>
    obtain ⟨o', b, hO', -, -, rfl⟩ := donate_eq_ok h
    by_cases he : w = maker ∧ i = id <;> simp [he, hO] at hc
  | createAta w' mt hw h => obtain ⟨-, rfl⟩ := createAta_eq_ok h; simp [hO] at hc
  | closeAta w' mt h => obtain ⟨-, rfl⟩ := closeAta_eq_ok h; simp [hO] at hc

end Escrow
