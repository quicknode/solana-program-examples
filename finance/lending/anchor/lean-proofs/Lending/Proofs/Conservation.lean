import Lending.Proofs.Step

/-!
# No run creates or destroys a token

`step_total`: every step moves each token's `total` exactly as it moves its `minted` count. A
liquidity token's `minted` is always 0, so its total never changes. A share token's `minted` is
its reserve's `share_mint_supply`, so the share tokens held in accounts, liquidity vaults and
collateral vaults always add up to it.
-/

namespace Lending

@[simp] theorem supplyOf_some (res : Reserve) : supplyOf (some res) = res.shareMintSupply := rfl
@[simp] theorem supplyOf_none : supplyOf none = 0 := rfl

/-- **No step creates or destroys a token**, beyond the share tokens a reserve mints and burns:
each token's total moves exactly as its `minted` count does. -/
theorem step_total {W : Nat} {s s' : State} (hinv : Inv W s) (h : Step W s s') (t : Token) :
    total W s' t + minted s t = total W s t + minted s' t := by
  cases h with
  | initializeLendingMarket signer m h =>
    obtain ⟨-, rfl⟩ := initializeLendingMarket_eq_ok h
    simp
  | initializeReserve signer m r mint config hr h =>
    obtain ⟨-, hnone, -, rfl⟩ := initializeReserve_eq_ok h
    have h1 := total_setReserve (W := W) (s := s) (some
        { lendingMarket := m, liquidityMint := mint, liquidityDecimals := s.decimals mint,
          availableLiquidity := 0, shareMintSupply := 0, borrowedPrincipal := 0,
          borrowAccumulationFactor := fixedPointScale, lastUpdateSlot := s.slot,
          lastAccrualTimestamp := s.now, accumulatedProgramFees := 0, config, vault := 0 }) t hr
    have h2 := minted_setReserve s r (some
        { lendingMarket := m, liquidityMint := mint, liquidityDecimals := s.decimals mint,
          availableLiquidity := 0, shareMintSupply := 0, borrowedPrincipal := 0,
          borrowAccumulationFactor := fixedPointScale, lastUpdateSlot := s.slot,
          lastAccrualTimestamp := s.now, accumulatedProgramFees := 0, config, vault := 0 }) t
    simp only [hnone, vaultOf_none, vaultOf_some, ite_self, supplyOf_none, supplyOf_some] at h1 h2 ⊢
    omega
  | updateReserveConfig signer r config h =>
    obtain ⟨res, res', hr, -, -, ha, rfl⟩ := updateReserveConfig_eq_ok h
    obtain ⟨-, -, -, hv, hs, -, hm, -⟩ := accrueInterest_inv (hinv.reserves r res hr) ha
    have h1 := total_setReserve (W := W) (s := s) (some { res' with config }) t
      (hinv.reserveRange r res hr)
    have h2 := minted_setReserve s r (some { res' with config }) t
    simp only [hr, vaultOf_some, supplyOf_some, hv, hs, hm] at h1 h2 ⊢
    omega
  | setPrice signer m mint mantissa exponent confidence h =>
    rw [setPrice_eq_ok h]; simp
  | collectProgramFees signer r dst h =>
    obtain ⟨res, b, hr, -, -, hvlt, hb, -, rfl⟩ := collectProgramFees_eq_ok h
    have hrW := hinv.reserveRange r res hr
    have h1 := total_setAta (W := W) (s := s) (w := dst) (t₀ := res.liquidityMint)
      (some (b + min res.accumulatedProgramFees res.availableLiquidity)) t (hinv.ataRange _ _ _ hb)
    have h2 := total_setReserve (W := W)
      (s := setAta s dst res.liquidityMint (some (b + min res.accumulatedProgramFees res.availableLiquidity)))
      (some { res with
        accumulatedProgramFees :=
          res.accumulatedProgramFees - min res.accumulatedProgramFees res.availableLiquidity,
        availableLiquidity :=
          res.availableLiquidity - min res.accumulatedProgramFees res.availableLiquidity,
        vault := res.vault - min res.accumulatedProgramFees res.availableLiquidity }) t hrW
    have h3 := minted_setReserve
      (setAta s dst res.liquidityMint (some (b + min res.accumulatedProgramFees res.availableLiquidity)))
      r (some { res with
        accumulatedProgramFees :=
          res.accumulatedProgramFees - min res.accumulatedProgramFees res.availableLiquidity,
        availableLiquidity :=
          res.availableLiquidity - min res.accumulatedProgramFees res.availableLiquidity,
        vault := res.vault - min res.accumulatedProgramFees res.availableLiquidity }) t
    simp only [hb, setAta_reserve, hr, vaultOf_some, supplyOf_some, minted_setAta,
      Option.getD_some] at h1 h2 h3 ⊢
    by_cases ht : t = res.liquidityMint
    · subst ht; simp only [ite_true] at h1 h2 ⊢; omega
    · simp only [ht, Ne.symm ht, ite_false] at h1 h2 ⊢; omega
  | refreshReserve r h =>
    obtain ⟨res, res', hr, ha, rfl⟩ := refreshReserve_eq_ok h
    obtain ⟨-, -, -, hv, hs, -, hm, -⟩ := accrueInterest_inv (hinv.reserves r res hr) ha
    have h1 := total_setReserve (W := W) (s := s) (some res') t (hinv.reserveRange r res hr)
    have h2 := minted_setReserve s r (some res') t
    simp only [hr, vaultOf_some, supplyOf_some, hv, hs, hm] at h1 h2 ⊢
    omega
  | depositReserveLiquidity signer r dst amount h =>
    obtain ⟨res, shares, b, c, hr, -, -, -, -, -, hb, hle, -, hc, -, rfl⟩ :=
      depositReserveLiquidity_eq_ok h
    have hrW := hinv.reserveRange r res hr
    have hsW := hinv.ataRange _ _ _ hb
    have hdW := ataRange_setAta (t := res.liquidityMint) (v := some (b - amount)) hinv.ataRange hsW
      _ _ _ hc
    have h1 := total_setAta (W := W) (s := s) (w := signer) (t₀ := res.liquidityMint)
      (some (b - amount)) t hsW
    have h2 := total_setAta (W := W) (s := setAta s signer res.liquidityMint (some (b - amount)))
      (w := dst) (t₀ := .share r) (some (c + shares)) t hdW
    have h3 := total_setReserve (W := W)
      (s := setAta (setAta s signer res.liquidityMint (some (b - amount))) dst (.share r)
        (some (c + shares)))
      (some { res with
        availableLiquidity := res.availableLiquidity + amount,
        shareMintSupply := res.shareMintSupply + shares,
        vault := res.vault + amount }) t hrW
    have h4 := minted_setReserve
      (setAta (setAta s signer res.liquidityMint (some (b - amount))) dst (.share r)
        (some (c + shares))) r
      (some { res with
        availableLiquidity := res.availableLiquidity + amount,
        shareMintSupply := res.shareMintSupply + shares,
        vault := res.vault + amount }) t
    simp only [hb, hc, setAta_reserve, hr, vaultOf_some, supplyOf_some, minted_setAta,
      Option.getD_some] at h1 h2 h3 h4 ⊢
    by_cases ht : t = res.liquidityMint
    · subst ht
      by_cases hs : res.liquidityMint = .share r
      · simp only [hs, ite_true] at h1 h2 h3 h4 ⊢; omega
      · simp only [hs, ite_true, ite_false] at h1 h2 h3 h4 ⊢; omega
    · simp only [ht, Ne.symm ht, ite_false] at h1 h3 ⊢
      by_cases hs : t = .share r
      · subst hs; simp only [ite_true] at h2 h4 ⊢; omega
      · simp only [hs, ite_false] at h2 h4 ⊢; omega
  | redeemReserveCollateral signer r dst shares h =>
    obtain ⟨res, amount, b, c, hr, -, -, -, -, hsh, hb, hle, hvl, hc, -, rfl⟩ :=
      redeemReserveCollateral_eq_ok h
    have hrW := hinv.reserveRange r res hr
    have hsW := hinv.ataRange _ _ _ hb
    have hdW := ataRange_setAta (t := .share r) (v := some (b - shares)) hinv.ataRange hsW
      _ _ _ hc
    have h1 := total_setAta (W := W) (s := s) (w := signer) (t₀ := .share r)
      (some (b - shares)) t hsW
    have h2 := total_setAta (W := W) (s := setAta s signer (.share r) (some (b - shares)))
      (w := dst) (t₀ := res.liquidityMint) (some (c + amount)) t hdW
    have h3 := total_setReserve (W := W)
      (s := setAta (setAta s signer (.share r) (some (b - shares))) dst res.liquidityMint
        (some (c + amount)))
      (some { res with
        availableLiquidity := res.availableLiquidity - amount,
        shareMintSupply := res.shareMintSupply - shares,
        vault := res.vault - amount }) t hrW
    have h4 := minted_setReserve
      (setAta (setAta s signer (.share r) (some (b - shares))) dst res.liquidityMint
        (some (c + amount))) r
      (some { res with
        availableLiquidity := res.availableLiquidity - amount,
        shareMintSupply := res.shareMintSupply - shares,
        vault := res.vault - amount }) t
    simp only [hb, hc, setAta_reserve, hr, vaultOf_some, supplyOf_some, minted_setAta,
      Option.getD_some] at h1 h2 h3 h4 ⊢
    by_cases ht : t = res.liquidityMint
    · subst ht
      by_cases hs : res.liquidityMint = .share r
      · simp only [hs, ite_true] at h1 h2 h3 h4 ⊢; omega
      · simp only [hs, ite_true, ite_false] at h1 h2 h3 h4 ⊢; omega
    · simp only [ht, Ne.symm ht, ite_false] at h2 h3 ⊢
      by_cases hs : t = .share r
      · subst hs; simp only [ite_true] at h1 h4 ⊢; omega
      · simp only [hs, ite_false] at h1 h4 ⊢; omega
  | initializeObligation signer m o ho h =>
    obtain ⟨-, rfl⟩ := initializeObligation_eq_ok h
    simp
  | refreshObligation o ob v hob => simp
  | closeObligation signer o h =>
    obtain ⟨ob, -, -, -, -, rfl⟩ := closeObligation_eq_ok h
    simp
  | depositObligationCollateral signer o r amount h =>
    obtain ⟨ob, res, deposits, b, hob, -, hr, -, -, hup, -, hb, hle, -, rfl⟩ :=
      depositObligationCollateral_eq_ok h
    have h1 := total_setAta (W := W) (s := s) (w := signer) (t₀ := .share r) (some (b - amount)) t
      (hinv.ataRange _ _ _ hb)
    have h2 := total_setShareVault (W := W) (s := setAta s signer (.share r) (some (b - amount)))
      (o := o) (r := r) (some ((s.shareVault o r).getD 0 + amount)) t (hinv.obligationRange o ob hob)
    simp only [hb, setAta_shareVault, Option.getD_some] at h1 h2 ⊢
    by_cases ht : t = .share r
    · subst ht; simp only [ite_true] at h1 h2 ⊢; (try simp); omega
    · simp only [ht, ite_false] at h1 h2 ⊢; (try simp); omega
  | withdrawObligationCollateral signer o r dst amount price h =>
    obtain ⟨ob, res, v, d, c, hob, -, hr, -, hv, -, hd, hle, -, hT, hc, -, rfl⟩ :=
      withdrawObligationCollateral_eq_ok h
    have h1 := total_setAta (W := W) (s := s) (w := dst) (t₀ := .share r)
      (some (c + if d - amount = 0 then v else amount)) t (hinv.ataRange _ _ _ hc)
    have h2 := total_setShareVault (W := W)
      (s := setAta s dst (.share r) (some (c + if d - amount = 0 then v else amount)))
      (o := o) (r := r) (if d - amount = 0 then none else some (v - amount)) t
      (hinv.obligationRange o ob hob)
    simp only [hc, hv, setAta_shareVault, Option.getD_some] at h1 h2 ⊢
    by_cases ht : t = .share r
    · subst ht; simp only [ite_true] at h1 h2 hT ⊢
      by_cases hz : d - amount = 0
      · simp only [hz, ite_true, Option.getD_none] at h1 h2 hT ⊢; (try simp); omega
      · simp only [hz, ite_false, Option.getD_some] at h1 h2 hT ⊢; (try simp); omega
    · simp only [ht, ite_false] at h1 h2 ⊢; (try simp); omega
  | borrowObligationLiquidity signer o r dst amount price h =>
    obtain ⟨ob, res, p, bv, sa, borrows, c, hob, -, hr, -, -, -, -, -, -, -, -, -, -, -, -, -,
      -, hvl, hc, -, rfl⟩ := borrowObligationLiquidity_eq_ok h
    have h1 := total_setAta (W := W) (s := s) (w := dst) (t₀ := res.liquidityMint)
      (some (c + amount)) t (hinv.ataRange _ _ _ hc)
    have h2 := total_setReserve (W := W) (s := setAta s dst res.liquidityMint (some (c + amount)))
      (some { res with
        borrowedPrincipal := res.borrowedPrincipal + sa,
        availableLiquidity := res.availableLiquidity - amount,
        vault := res.vault - amount }) t (hinv.reserveRange r res hr)
    have h3 := minted_setReserve (setAta s dst res.liquidityMint (some (c + amount))) r
      (some { res with
        borrowedPrincipal := res.borrowedPrincipal + sa,
        availableLiquidity := res.availableLiquidity - amount,
        vault := res.vault - amount }) t
    simp only [hc, setAta_reserve, hr, vaultOf_some, supplyOf_some, minted_setAta,
      Option.getD_some] at h1 h2 h3 ⊢
    by_cases ht : t = res.liquidityMint
    · subst ht; simp only [ite_true] at h1 h2 ⊢; (try simp); omega
    · simp only [ht, Ne.symm ht, ite_false] at h1 h2 ⊢; (try simp); omega
  | repayObligationLiquidity signer o r amount h =>
    obtain ⟨ob, res, principal, debt, scaled, b, hob, hr, -, -, -, -, -, -, -, -, -, -, hb, hle,
      -, rfl⟩ := repayObligationLiquidity_eq_ok h
    have h1 := total_setAta (W := W) (s := s) (w := signer) (t₀ := res.liquidityMint)
      (some (b - min amount debt)) t (hinv.ataRange _ _ _ hb)
    have h2 := total_setReserve (W := W)
      (s := setAta s signer res.liquidityMint (some (b - min amount debt)))
      (some { res with
        borrowedPrincipal := res.borrowedPrincipal - min scaled principal,
        availableLiquidity := res.availableLiquidity + min amount debt,
        vault := res.vault + min amount debt }) t (hinv.reserveRange r res hr)
    have h3 := minted_setReserve (setAta s signer res.liquidityMint (some (b - min amount debt))) r
      (some { res with
        borrowedPrincipal := res.borrowedPrincipal - min scaled principal,
        availableLiquidity := res.availableLiquidity + min amount debt,
        vault := res.vault + min amount debt }) t
    simp only [hb, setAta_reserve, hr, vaultOf_some, supplyOf_some, minted_setAta,
      Option.getD_some] at h1 h2 h3 ⊢
    by_cases ht : t = res.liquidityMint
    · subst ht; simp only [ite_true] at h1 h2 ⊢; (try simp); omega
    · simp only [ht, Ne.symm ht, ite_false] at h1 h2 ⊢; (try simp); omega
  | liquidateObligation signer o rr cr dst amount repayPrice collateralPrice h =>
    obtain ⟨ob, rres, cres, v, rp, cp, principal, deposited, m, seized, scaled, b, c, hob, hrr, -,
      -, -, hv, -, -, -, -, -, -, -, -, -, -, -, -, -, -, hsd, -, -, -, hb, hle, -, hT, hc, -, rfl⟩ :=
      liquidateObligation_eq_ok h
    have hsW := hinv.ataRange _ _ _ hb
    have hdW := ataRange_setAta (t := rres.liquidityMint) (v := some (b - min amount m))
      hinv.ataRange hsW _ _ _ hc
    have h1 := total_setAta (W := W) (s := s) (w := signer) (t₀ := rres.liquidityMint)
      (some (b - min amount m)) t hsW
    have h2 := total_setReserve (W := W)
      (s := setAta s signer rres.liquidityMint (some (b - min amount m)))
      (some { rres with
        borrowedPrincipal := rres.borrowedPrincipal - min scaled principal,
        availableLiquidity := rres.availableLiquidity + min amount m,
        vault := rres.vault + min amount m }) t (hinv.reserveRange rr rres hrr)
    have h3 := total_setAta (W := W)
      (s := setReserve (setAta s signer rres.liquidityMint (some (b - min amount m))) rr
        (some { rres with
          borrowedPrincipal := rres.borrowedPrincipal - min scaled principal,
          availableLiquidity := rres.availableLiquidity + min amount m,
          vault := rres.vault + min amount m }))
      (w := dst) (t₀ := .share cr)
      (some (c + if deposited - seized = 0 then v else seized)) t hdW
    have h4 := total_setShareVault (W := W)
      (s := setAta (setReserve (setAta s signer rres.liquidityMint (some (b - min amount m))) rr
        (some { rres with
          borrowedPrincipal := rres.borrowedPrincipal - min scaled principal,
          availableLiquidity := rres.availableLiquidity + min amount m,
          vault := rres.vault + min amount m })) dst (.share cr)
          (some (c + if deposited - seized = 0 then v else seized)))
      (o := o) (r := cr) (if deposited - seized = 0 then none else some (v - seized)) t
      (hinv.obligationRange o ob hob)
    have h5 := minted_setReserve (setAta s signer rres.liquidityMint (some (b - min amount m))) rr
      (some { rres with
        borrowedPrincipal := rres.borrowedPrincipal - min scaled principal,
        availableLiquidity := rres.availableLiquidity + min amount m,
        vault := rres.vault + min amount m }) t
    simp only [hb, hc, hv, setAta_reserve, setReserve_ata, setAta_shareVault, setReserve_shareVault,
      hrr, vaultOf_some, supplyOf_some, minted_setAta, minted_setShareVault, minted_setObligation,
      total_setObligation, Option.getD_some]
      at h1 h2 h3 h4 h5 ⊢
    have hm1 : minted (setReserve (setAta s signer rres.liquidityMint (some (b - min amount m))) rr
        (some { rres with
          borrowedPrincipal := rres.borrowedPrincipal - min scaled principal,
          availableLiquidity := rres.availableLiquidity + min amount m,
          vault := rres.vault + min amount m })) t = minted s t := by
      have := h5; split at this <;> omega
    rw [hm1]
    by_cases ht : t = rres.liquidityMint
    · subst ht
      by_cases hs : rres.liquidityMint = .share cr
      · simp only [hs, ite_true] at h1 h2 h3 h4 hT ⊢
        by_cases hz : deposited - seized = 0
        · simp only [hz, ite_true, Option.getD_none] at h1 h2 h3 h4 hT ⊢; omega
        · simp only [hz, ite_false, Option.getD_some] at h1 h2 h3 h4 hT ⊢; omega
      · simp only [hs, ite_true, ite_false] at h1 h2 h3 h4 ⊢; omega
    · simp only [ht, Ne.symm ht, ite_false] at h1 h2 ⊢
      by_cases hs : t = .share cr
      · subst hs; simp only [ite_true] at h3 h4 hT ⊢
        by_cases hz : deposited - seized = 0
        · simp only [hz, ite_true, Option.getD_none] at h3 h4 hT ⊢; omega
        · simp only [hz, ite_false, Option.getD_some] at h3 h4 hT ⊢; omega
      · simp only [hs, ite_false] at h3 h4 ⊢; omega
  | transfer src dst t₀ amount h =>
    obtain ⟨hne, b, c, hb, hle, hc, -, rfl⟩ := transfer_eq_ok h
    have h1 := total_setAta (W := W) (s := s) (w := src) (t₀ := t₀) (some (b - amount)) t
      (hinv.ataRange _ _ _ hb)
    have h2 := total_setAta (W := W) (s := setAta s src t₀ (some (b - amount))) (w := dst) (t₀ := t₀)
      (some (c + amount)) t (hinv.ataRange _ _ _ hc)
    simp only [hb, setAta_ata, Ne.symm hne, false_and, ite_false, hc, Option.getD_some] at h1 h2 ⊢
    by_cases ht : t = t₀
    · subst ht; simp only [ite_true] at h1 h2 ⊢; (try simp); omega
    · simp only [ht, ite_false] at h1 h2 ⊢; (try simp); omega
  | donateReserve src r amount h =>
    obtain ⟨res, b, hr, hb, hle, rfl⟩ := donateReserve_eq_ok h
    have h1 := total_setAta (W := W) (s := s) (w := src) (t₀ := res.liquidityMint)
      (some (b - amount)) t (hinv.ataRange _ _ _ hb)
    have h2 := total_setReserve (W := W) (s := setAta s src res.liquidityMint (some (b - amount)))
      (some { res with vault := res.vault + amount }) t (hinv.reserveRange r res hr)
    have h3 := minted_setReserve (setAta s src res.liquidityMint (some (b - amount))) r
      (some { res with vault := res.vault + amount }) t
    simp only [hb, setAta_reserve, hr, vaultOf_some, supplyOf_some, minted_setAta,
      Option.getD_some] at h1 h2 h3 ⊢
    by_cases ht : t = res.liquidityMint
    · subst ht; simp only [ite_true] at h1 h2 ⊢; (try simp); omega
    · simp only [ht, Ne.symm ht, ite_false] at h1 h2 ⊢; (try simp); omega
  | donateShareVault src o r amount h =>
    obtain ⟨v, b, hv, hb, hle, rfl⟩ := donateShareVault_eq_ok h
    obtain ⟨ob, hob, -⟩ := hinv.vaultOwned o r v hv
    have h1 := total_setAta (W := W) (s := s) (w := src) (t₀ := .share r) (some (b - amount)) t
      (hinv.ataRange _ _ _ hb)
    have h2 := total_setShareVault (W := W) (s := setAta s src (.share r) (some (b - amount)))
      (o := o) (r := r) (some (v + amount)) t (hinv.obligationRange o ob hob)
    simp only [hb, hv, setAta_shareVault, Option.getD_some, minted_setShareVault, minted_setAta]
      at h1 h2 ⊢
    by_cases ht : t = .share r
    · subst ht; simp only [ite_true] at h1 h2 ⊢; omega
    · simp only [ht, ite_false] at h1 h2 ⊢; omega
  | createAta w t₀ hw h =>
    obtain ⟨hA, rfl⟩ := createAta_eq_ok h
    rw [total_setAta_same (by simp [hA]) t, minted_setAta]
  | closeAta w t₀ h =>
    obtain ⟨hA, rfl⟩ := closeAta_eq_ok h
    rw [total_setAta_same (by simp [hA]) t, minted_setAta]
  | tick slot now hs => simp

end Lending

namespace Lending

theorem sumTo_zero (n : Nat) : sumTo n (fun _ => 0) = 0 := by
  induction n with
  | zero => rfl
  | succ n ih => simp [sumTo, ih]

/-- At the start of a run no share token is held anywhere. -/
theorem Init.total_share {W : Nat} {s : State} (h : Init W s) (r : ReserveId) :
    total W s (.share r) = 0 := by
  unfold total collateralOf
  have e1 : sumTo W (fun w => (s.ata w (.share r)).getD 0) = 0 := by
    rw [sumTo_congr (g := fun _ => 0) (fun w _ => h.noShares w r), sumTo_zero]
  have e2 : sumTo W (fun r' => vaultOf (s.reserve r') (.share r)) = 0 := by
    rw [sumTo_congr (g := fun _ => 0) (fun r' _ => by simp [h.noReserves r', vaultOf]), sumTo_zero]
  have e3 : sumTo W (fun o => (s.shareVault o r).getD 0) = 0 := by
    rw [sumTo_congr (g := fun _ => 0) (fun o _ => by simp [h.noVaults o r]), sumTo_zero]
  simp only [e1, e2, e3]

theorem Init.minted {W : Nat} {s : State} (h : Init W s) (t : Token) : minted s t = 0 := by
  cases t with
  | liq m => rfl
  | share r => simp [Lending.minted, h.noReserves r]

/-- Every run moves each token's total exactly as it moves its `minted` count. -/
theorem reachable_total_minted {W : Nat} {s₀ s : State} (h₀ : Init W s₀) (h : Reachable W s₀ s)
    (t : Token) : total W s t + minted s₀ t = total W s₀ t + minted s t := by
  induction h with
  | init => rfl
  | step hr hs ih =>
    have := step_total (reachable_inv h₀ hr) hs t
    omega

/-- **(a) No run creates or destroys a liquidity token**: its total over every wallet's account
and every reserve's liquidity vault is the same after a run as before it. -/
theorem reachable_total {W : Nat} {s₀ s : State} (h₀ : Init W s₀) (h : Reachable W s₀ s)
    (m : Nat) : total W s (.liq m) = total W s₀ (.liq m) := by
  have := reachable_total_minted h₀ h (.liq m)
  simp only [Lending.minted] at this
  omega

/-- **(a) Share tokens match `share_mint_supply`**: after any run, the share tokens of reserve
`r` held in wallets' accounts, in liquidity vaults and in obligations' collateral vaults add up to
exactly the reserve's `share_mint_supply` (0 before the reserve exists). -/
theorem reachable_shares {W : Nat} {s₀ s : State} (h₀ : Init W s₀) (h : Reachable W s₀ s)
    (r : ReserveId) : total W s (.share r) = minted s (.share r) := by
  have := reachable_total_minted h₀ h (.share r)
  rw [h₀.total_share, h₀.minted] at this
  omega

end Lending
