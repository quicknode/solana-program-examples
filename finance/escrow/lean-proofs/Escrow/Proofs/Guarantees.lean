import Escrow.Proofs.Invariant

/-!
# What each party is guaranteed

On every reachable state:

* `take_terms`: a successful `take_offer` pays the taker the whole vault, at least
  `minimum_token_a_out` and at least what the maker deposited, for exactly the token B the offer
  wants, at most `maximum_token_b_in`, and that token B reaches the maker.
* `take_succeeds_iff`: `take_offer` succeeds exactly when the offer exists, the taker is not its
  maker, the terms still hold, both token-B ATAs exist and the taker holds the token B the offer
  wants. No overflow can stop it.
* `cancel_succeeds_iff`: the maker's `cancel_offer` succeeds whenever their token-A ATA exists,
  so no one can lock a maker's tokens in a vault.
-/

namespace Escrow

theorem getD_vault_le_total {W I : Nat} {s : State} {w maker : Wallet} {id : Nat} {o : Offer}
    (hw : w < W) (hm : maker < W) (hi : id < I) (hO : s.offer maker id = some o) :
    (s.ata w o.mintA).getD 0 + o.vault ≤ total W I s o.mintA := by
  unfold total
  have h1 := le_sumTo (f := fun x => (s.ata x o.mintA).getD 0) hw
  have h2 := le_sumTo (f := fun x => vaultOf (s.offer maker x) o.mintA) hi
  have h3 := le_sumTo (f := fun y => sumTo I (fun x => vaultOf (s.offer y x) o.mintA)) hm
  simp only [hO, vaultOf_some, ite_true] at h1 h2 h3
  omega

/-- **A successful take keeps the terms the taker signed for.** This holds whatever happened to
the offer before: if the maker cancelled it and made a new one at the same id with worse terms,
the take either meets the taker's bounds or fails. -/
theorem take_terms {W I : Nat} {s s' : State} (hinv : Inv W I s) {taker maker : Wallet}
    {id minimumOut maximumIn : Nat} (h : takeOffer s taker maker id minimumOut maximumIn = .ok s') :
    ∃ o, s.offer maker id = some o ∧
      minimumOut ≤ o.vault ∧ o.deposited ≤ o.vault ∧ o.wanted ≤ maximumIn ∧
      (s'.ata taker o.mintA).getD 0 = (s.ata taker o.mintA).getD 0 + o.vault ∧
      (s'.ata taker o.mintB).getD 0 + o.wanted = (s.ata taker o.mintB).getD 0 ∧
      (s'.ata maker o.mintB).getD 0 = (s.ata maker o.mintB).getD 0 + o.wanted ∧
      s'.offer maker id = none := by
  have hO : ∃ o, s.offer maker id = some o := by
    unfold takeOffer at h; split at h
    · cases h
    · exact ⟨_, by assumption⟩
  obtain ⟨o, hO⟩ := hO
  obtain ⟨hmint, -⟩ := hinv.mints _ _ _ hO
  have hBA : o.mintB ≠ o.mintA := Ne.symm hmint
  obtain ⟨htm, hmin, hmax, bt, bm, hT, hM, hle, -, -, rfl⟩ := (takeOffer_eq_ok hO hmint).mp h
  refine ⟨o, hO, hmin, (hinv.backed _ _ _ hO).2, hmax, ?_, ?_, ?_, by simp⟩
  · simp
  · simp [hBA, htm, hT]; omega
  · simp [hBA, Ne.symm htm, hM]

/-- **When a take succeeds.** On a reachable state, `take_offer` on an open offer succeeds exactly
when the taker is not the maker, the vault holds at least `minimumOut`, the offer wants at most
`maximumIn`, both wallets' token-B ATAs exist, and the taker holds at least the token B the
offer wants. Neither transfer into an ATA can overflow. -/
theorem take_succeeds_iff {W I : Nat} {s : State} (hinv : Inv W I s) {taker maker : Wallet}
    {id minimumOut maximumIn : Nat} {o : Offer} (ht : taker < W) (hO : s.offer maker id = some o) :
    (∃ s', takeOffer s taker maker id minimumOut maximumIn = .ok s') ↔
      taker ≠ maker ∧ minimumOut ≤ o.vault ∧ o.wanted ≤ maximumIn ∧
      ∃ bt bm, s.ata taker o.mintB = some bt ∧ s.ata maker o.mintB = some bm ∧ o.wanted ≤ bt := by
  obtain ⟨hmint, -⟩ := hinv.mints _ _ _ hO
  obtain ⟨hw, hi⟩ := hinv.range _ _ _ hO
  constructor
  · rintro ⟨s', h⟩
    obtain ⟨htm, hmin, hmax, bt, bm, hT, hM, hle, -⟩ := (takeOffer_eq_ok hO hmint).mp h
    exact ⟨htm, hmin, hmax, bt, bm, hT, hM, hle⟩
  · rintro ⟨htm, hmin, hmax, bt, bm, hT, hM, hle⟩
    have hB := two_atas_le_total (I := I) ht hw htm hT hM
    have hA := getD_vault_le_total (w := taker) ht hw hi hO
    have sB := hinv.supply o.mintB
    have sA := hinv.supply o.mintA
    exact ⟨_, (takeOffer_eq_ok hO hmint).mpr ⟨htm, hmin, hmax, bt, bm, hT, hM, hle, by omega,
      by omega, rfl⟩⟩

/-- **No one can lock a maker's tokens.** On a reachable state, the maker's `cancel_offer` on
their open offer succeeds exactly when their token-A ATA exists; returning the vault can never
overflow it. Anyone can create that ATA. -/
theorem cancel_succeeds_iff {W I : Nat} {s : State} (hinv : Inv W I s) {signer maker : Wallet}
    {id : Nat} {o : Offer} (hO : s.offer maker id = some o) :
    (∃ s', cancelOffer s signer maker id = .ok s') ↔
      signer = maker ∧ (s.ata maker o.mintA).isSome := by
  obtain ⟨hw, hi⟩ := hinv.range _ _ _ hO
  constructor
  · rintro ⟨s', h⟩
    obtain ⟨hs, b, hb, -⟩ := (cancelOffer_eq_ok hO).mp h
    simp [hs, hb]
  · rintro ⟨hs, hA⟩
    obtain ⟨b, hb⟩ := Option.isSome_iff_exists.mp hA
    have hle := getD_vault_le_total (w := maker) hw hw hi hO
    have hsup := hinv.supply o.mintA
    simp only [hb, Option.getD_some] at hle
    exact ⟨_, (cancelOffer_eq_ok hO).mpr ⟨hs, b, hb, by omega, rfl⟩⟩

/-- **A cancel returns everything.** A successful `cancel_offer` puts the whole vault, at least
what the maker deposited, back in the maker's token-A ATA and closes the offer. -/
theorem cancel_returns {W I : Nat} {s s' : State} (hinv : Inv W I s) {signer maker : Wallet}
    {id : Nat} (h : cancelOffer s signer maker id = .ok s') :
    ∃ o, s.offer maker id = some o ∧ signer = maker ∧ o.deposited ≤ o.vault ∧
      (s'.ata maker o.mintA).getD 0 = (s.ata maker o.mintA).getD 0 + o.vault ∧
      s'.offer maker id = none := by
  have hO : ∃ o, s.offer maker id = some o := by
    unfold cancelOffer at h; split at h
    · cases h
    · exact ⟨_, by assumption⟩
  obtain ⟨o, hO⟩ := hO
  obtain ⟨hs, b, hb, -, rfl⟩ := (cancelOffer_eq_ok hO).mp h
  exact ⟨o, hO, hs, (hinv.backed _ _ _ hO).2, by simp [hb], by simp⟩

end Escrow
