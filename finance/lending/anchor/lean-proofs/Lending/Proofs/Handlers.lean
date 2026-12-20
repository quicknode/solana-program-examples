import Lending.Proofs.Basic

/-!
# When each operation succeeds

One lemma per operation: when it returns `.ok s'`, its checks passed and `s'` is the stated
update. Every later proof starts from these.
-/

namespace Lending

theorem requireRefreshed_eq_ok {s : State} {ob : Obligation} {u : Unit} :
    requireRefreshed s ob = .ok u ↔ ob.stale = false ∧ ob.lastUpdateSlot = s.slot := by
  simp [requireRefreshed]

/-- Split every check of a `do` block in a hypothesis. -/
macro "unfold_ok" h:ident : tactic =>
  `(tactic| simp only [bind_eq_ok, require_eq_ok, getSome_eq_ok, checkU64_eq_ok, checkU128_eq_ok,
    checkedSub_eq_ok, pure_eq_ok, exists_const, debit_eq_ok, credit_eq_ok,
    requireRefreshed_eq_ok] at $h:ident)

theorem validate_eq_ok {c : ReserveConfig} {u : Unit} : c.validate = .ok u ↔ c.Valid := by
  simp only [ReserveConfig.validate, ReserveConfig.Valid, bind_eq_ok, require_eq_ok, exists_const]

/-! ## Interest -/

/-- One accrual multiplies the factor by a growth factor `g ≥ FIXED_POINT_SCALE`, rounding up,
and adds to the fees `reserve_factor_bps` of the interest it added, rounding up. -/
theorem accrueStep_eq_ok {r r' : Reserve} {e : Nat} (h : r.accrueStep e = .ok r') :
    ∃ g, fixedPointScale ≤ g ∧ r' = { r with
      borrowAccumulationFactor :=
        (r.borrowAccumulationFactor * g + (fixedPointScale - 1)) / fixedPointScale,
      accumulatedProgramFees := r.accumulatedProgramFees +
        ((debtOf r.borrowedPrincipal
            ((r.borrowAccumulationFactor * g + (fixedPointScale - 1)) / fixedPointScale) -
          debtOf r.borrowedPrincipal r.borrowAccumulationFactor) * r.config.reserveFactorBps +
            (bpsDenominator - 1)) / bpsDenominator } := by
  unfold Reserve.accrueStep at h
  simp only [bind_eq_ok, checkU64_eq_ok, checkU128_eq_ok, pure_eq_ok, mulDivCeil_eq_ok,
    currentBorrowedAmount_eq_ok] at h
  obtain ⟨_, ⟨-, -, -, rfl⟩, _, -, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩, _, ⟨-, -, -, rfl⟩, _, ⟨-, -, -, rfl⟩,
    _, ⟨-, -, -, rfl⟩, _, ⟨-, rfl⟩, _, ⟨-, rfl⟩, rfl⟩ := h
  exact ⟨_, Nat.le_add_right _ _, rfl⟩

/-- `accrue_interest` changes only the factor, the fees and the two clocks. The factor and fees
stay put, or move as one `accrueStep` moves them. -/
theorem accrueInterest_eq_ok {r r' : Reserve} {slot now : Nat} (h : r.accrueInterest slot now = .ok r') :
    ∃ f fee, r' = { r with
        borrowAccumulationFactor := f,
        accumulatedProgramFees := r.accumulatedProgramFees + fee,
        lastAccrualTimestamp := if r.lastAccrualTimestamp < now then now else r.lastAccrualTimestamp,
        lastUpdateSlot := slot } ∧
      ((f = r.borrowAccumulationFactor ∧ fee = 0) ∨
        ∃ g, fixedPointScale ≤ g ∧
          f = (r.borrowAccumulationFactor * g + (fixedPointScale - 1)) / fixedPointScale ∧
          fee = ((debtOf r.borrowedPrincipal f - debtOf r.borrowedPrincipal r.borrowAccumulationFactor) *
            r.config.reserveFactorBps + (bpsDenominator - 1)) / bpsDenominator) := by
  unfold Reserve.accrueInterest Reserve.accrueIfDue at h
  by_cases ht : r.lastAccrualTimestamp < now
  · by_cases hp : 0 < r.borrowedPrincipal
    · simp only [ht, hp, ite_true, bind_eq_ok, pure_eq_ok] at h
      obtain ⟨_, ⟨r1, h1, rfl⟩, rfl⟩ := h
      obtain ⟨g, hg, rfl⟩ := accrueStep_eq_ok h1
      exact ⟨_, _, by simp [ht], Or.inr ⟨g, hg, rfl, rfl⟩⟩
    · simp only [ht, hp, ite_true, ite_false, bind_eq_ok, pure_eq_ok] at h
      obtain ⟨_, rfl, rfl⟩ := h
      exact ⟨_, 0, by simp [ht], Or.inl ⟨rfl, rfl⟩⟩
  · simp only [ht, ite_false, bind_eq_ok, pure_eq_ok] at h
    obtain ⟨_, rfl, rfl⟩ := h
    exact ⟨_, 0, by simp [ht], Or.inl ⟨rfl, rfl⟩⟩

/-! ## Administration -/

theorem initializeLendingMarket_eq_ok {s s' : State} {signer : Wallet} {m : MarketId}
    (h : initializeLendingMarket s signer m = .ok s') :
    s.market m = none ∧ s' = setMarket s m (some { owner := signer }) := by
  unfold initializeLendingMarket at h; unfold_ok h
  obtain ⟨h1, rfl⟩ := h
  exact ⟨h1, rfl⟩

theorem initializeReserve_eq_ok {s s' : State} {signer : Wallet} {m : MarketId} {r : ReserveId}
    {mint : Token} {config : ReserveConfig} (h : initializeReserve s signer m r mint config = .ok s') :
    (∃ market, s.market m = some market ∧ signer = market.owner) ∧ s.reserve r = none ∧
      config.Valid ∧
      s' = setReserve s r (some
        { lendingMarket := m, liquidityMint := mint, liquidityDecimals := s.decimals mint,
          availableLiquidity := 0, shareMintSupply := 0, borrowedPrincipal := 0,
          borrowAccumulationFactor := fixedPointScale, lastUpdateSlot := s.slot,
          lastAccrualTimestamp := s.now, accumulatedProgramFees := 0, config, vault := 0 }) := by
  unfold initializeReserve at h; unfold_ok h
  obtain ⟨mk, hm, hs, hr, -, _, -, _, hv, rfl⟩ := h
  exact ⟨⟨mk, hm, hs⟩, hr, validate_eq_ok.mp hv, rfl⟩

theorem updateReserveConfig_eq_ok {s s' : State} {signer : Wallet} {r : ReserveId}
    {config : ReserveConfig} (h : updateReserveConfig s signer r config = .ok s') :
    ∃ res res', s.reserve r = some res ∧ config.Valid ∧
      res.config.liquidationThresholdBps ≤ config.liquidationThresholdBps ∧
      res.accrueInterest s.slot s.now = .ok res' ∧ s' = setReserve s r (some { res' with config }) := by
  unfold updateReserveConfig at h; unfold_ok h
  obtain ⟨res, hr, mk, -, -, _, hv, hl, res', ha, rfl⟩ := h
  exact ⟨res, res', hr, validate_eq_ok.mp hv, hl, ha, rfl⟩

theorem setPrice_eq_ok {s s' : State} {signer : Wallet} {m : MarketId} {mint : Token}
    {mantissa exponent : Int} {confidence : Nat}
    (h : setPrice s signer m mint mantissa exponent confidence = .ok s') :
    s' = setPriceFeed s m mint (some
      { priceMantissa := mantissa, exponent, confidence, lastUpdatedSlot := s.slot }) := by
  unfold setPrice at h; unfold_ok h
  obtain ⟨_, -, -, -, rfl⟩ := h
  rfl

theorem collectProgramFees_eq_ok {s s' : State} {signer : Wallet} {r : ReserveId} {dst : Wallet}
    (h : collectProgramFees s signer r dst = .ok s') :
    ∃ res b, s.reserve r = some res ∧ res.lastUpdateSlot = s.slot ∧
      0 < min res.accumulatedProgramFees res.availableLiquidity ∧
      min res.accumulatedProgramFees res.availableLiquidity ≤ res.vault ∧
      s.ata dst res.liquidityMint = some b ∧
      b + min res.accumulatedProgramFees res.availableLiquidity < u64Limit ∧
      s' = setReserve (setAta s dst res.liquidityMint
          (some (b + min res.accumulatedProgramFees res.availableLiquidity))) r (some { res with
        accumulatedProgramFees :=
          res.accumulatedProgramFees - min res.accumulatedProgramFees res.availableLiquidity,
        availableLiquidity :=
          res.availableLiquidity - min res.accumulatedProgramFees res.availableLiquidity,
        vault := res.vault - min res.accumulatedProgramFees res.availableLiquidity }) := by
  unfold collectProgramFees at h; unfold_ok h
  obtain ⟨res, hr, mk, -, -, h1, h2, h3, _, ⟨b, hb, h4, rfl⟩, rfl⟩ := h
  exact ⟨res, b, hr, h1, h2, h3, hb, h4, rfl⟩

/-! ## Suppliers -/

theorem refreshReserve_eq_ok {s s' : State} {r : ReserveId} (h : refreshReserve s r = .ok s') :
    ∃ res res', s.reserve r = some res ∧ res.accrueInterest s.slot s.now = .ok res' ∧
      s' = setReserve s r (some res') := by
  unfold refreshReserve at h; unfold_ok h
  obtain ⟨res, hr, res', ha, rfl⟩ := h
  exact ⟨res, res', hr, ha, rfl⟩

theorem depositReserveLiquidity_eq_ok {s s' : State} {signer : Wallet} {r : ReserveId}
    {dst : Wallet} {amount : Nat} (h : depositReserveLiquidity s signer r dst amount = .ok s') :
    ∃ res shares b c, s.reserve r = some res ∧ 0 < amount ∧ res.lastUpdateSlot = s.slot ∧
      res.depositShares amount = .ok shares ∧ res.availableLiquidity + amount < u64Limit ∧
      res.shareMintSupply + shares < u64Limit ∧
      s.ata signer res.liquidityMint = some b ∧ amount ≤ b ∧ res.vault + amount < u64Limit ∧
      (setAta s signer res.liquidityMint (some (b - amount))).ata dst (.share r) = some c ∧
      c + shares < u64Limit ∧
      s' = setReserve (setAta (setAta s signer res.liquidityMint (some (b - amount))) dst (.share r)
          (some (c + shares))) r (some { res with
        availableLiquidity := res.availableLiquidity + amount,
        shareMintSupply := res.shareMintSupply + shares,
        vault := res.vault + amount }) := by
  unfold depositReserveLiquidity at h; unfold_ok h
  obtain ⟨res, hr, h0, hf, shares, hs, _, ⟨h1, rfl⟩, _, ⟨h2, rfl⟩, _, ⟨b, hb, hle, rfl⟩, hv,
    _, ⟨c, hc, h3, rfl⟩, rfl⟩ := h
  exact ⟨res, shares, b, c, hr, h0, hf, hs, h1, h2, hb, hle, hv, hc, h3, rfl⟩

theorem redeemReserveCollateral_eq_ok {s s' : State} {signer : Wallet} {r : ReserveId}
    {dst : Wallet} {shares : Nat} (h : redeemReserveCollateral s signer r dst shares = .ok s') :
    ∃ res amount b c, s.reserve r = some res ∧ 0 < shares ∧ res.lastUpdateSlot = s.slot ∧
      res.redeemAmount shares = .ok amount ∧ amount ≤ res.availableLiquidity ∧
      shares ≤ res.shareMintSupply ∧ s.ata signer (.share r) = some b ∧ shares ≤ b ∧
      amount ≤ res.vault ∧
      (setAta s signer (.share r) (some (b - shares))).ata dst res.liquidityMint = some c ∧
      c + amount < u64Limit ∧
      s' = setReserve (setAta (setAta s signer (.share r) (some (b - shares))) dst res.liquidityMint
          (some (c + amount))) r (some { res with
        availableLiquidity := res.availableLiquidity - amount,
        shareMintSupply := res.shareMintSupply - shares,
        vault := res.vault - amount }) := by
  unfold redeemReserveCollateral at h; unfold_ok h
  obtain ⟨res, hr, h0, hf, amount, ha, h1, _, ⟨h2, rfl⟩, _, ⟨b, hb, hle, rfl⟩, hv,
    _, ⟨c, hc, h3, rfl⟩, rfl⟩ := h
  exact ⟨res, amount, b, c, hr, h0, hf, ha, h1, h2, hb, hle, hv, hc, h3, rfl⟩

/-! ## Obligations -/

theorem initializeObligation_eq_ok {s s' : State} {signer : Wallet} {m : MarketId}
    {o : ObligationId} (h : initializeObligation s signer m o = .ok s') :
    s.obligation o = none ∧ s' = setObligation s o (some
      { lendingMarket := m, owner := signer, lastUpdateSlot := s.slot, stale := true,
        depositedValue := 0, borrowedValue := 0, allowedBorrowValue := 0,
        unhealthyBorrowValue := 0, deposits := [], borrows := [] }) := by
  unfold initializeObligation at h; unfold_ok h
  obtain ⟨_, -, h1, rfl⟩ := h
  exact ⟨h1, rfl⟩

theorem refreshObligation_eq_ok {s s' : State} {o : ObligationId}
    {prices : ReserveId → Except Failure Nat} (h : refreshObligation s o prices = .ok s') :
    ∃ ob v, s.obligation o = some ob ∧ s' = setObligation s o (some (ob.refreshed v s.slot)) := by
  unfold refreshObligation at h; unfold_ok h
  obtain ⟨ob, hob, ⟨dv, av, uv⟩, -, bv, -, rfl⟩ := h
  exact ⟨ob, _, hob, rfl⟩

/-- The real `refresh_obligation` is a step of a run: whatever it computes, it writes cached
values and marks the obligation refreshed, which the `refreshObligation` step allows for any
values. -/
theorem refreshObligation_step {W : Nat} {s s' : State} {o : ObligationId}
    {prices : ReserveId → Except Failure Nat} (h : refreshObligation s o prices = .ok s') :
    Step W s s' := by
  obtain ⟨ob, v, hob, rfl⟩ := refreshObligation_eq_ok h
  exact Step.refreshObligation o ob v hob

theorem closeObligation_eq_ok {s s' : State} {signer : Wallet} {o : ObligationId}
    (h : closeObligation s signer o = .ok s') :
    ∃ ob, s.obligation o = some ob ∧ signer = ob.owner ∧ ob.deposits = [] ∧ ob.borrows = [] ∧
      s' = setObligation s o none := by
  unfold closeObligation at h; unfold_ok h
  obtain ⟨ob, hob, h1, ⟨h2, h3⟩, rfl⟩ := h
  exact ⟨ob, hob, h1, h2, h3, rfl⟩

theorem depositObligationCollateral_eq_ok {s s' : State} {signer : Wallet} {o : ObligationId}
    {r : ReserveId} {amount : Nat} (h : depositObligationCollateral s signer o r amount = .ok s') :
    ∃ ob res deposits b, s.obligation o = some ob ∧ signer = ob.owner ∧ s.reserve r = some res ∧
      res.lendingMarket = ob.lendingMarket ∧ 0 < amount ∧ upsert ob.deposits r = .ok deposits ∧
      (lookup deposits r).getD 0 + amount < u64Limit ∧
      s.ata signer (.share r) = some b ∧ amount ≤ b ∧
      (s.shareVault o r).getD 0 + amount < u64Limit ∧
      s' = setObligation (setShareVault (setAta s signer (.share r) (some (b - amount))) o r
          (some ((s.shareVault o r).getD 0 + amount))) o (some { ob with
        deposits := setEntry deposits r ((lookup deposits r).getD 0 + amount), stale := true }) := by
  unfold depositObligationCollateral at h; unfold_ok h
  obtain ⟨ob, hob, h1, res, hr, h2, h0, deposits, hd, _, ⟨h3, rfl⟩, _, ⟨b, hb, hle, rfl⟩, h4,
    rfl⟩ := h
  exact ⟨ob, res, deposits, b, hob, h1, hr, h2, h0, hd, h3, hb, hle, h4, rfl⟩

theorem withdrawCheck_eq_ok {s : State} {ob : Obligation} {res : Reserve} {amount : Nat}
    {price : Except Failure Nat} {u : Unit} (h : withdrawCheck s ob res amount price = .ok u) :
    ob.borrows = [] ∨
      (ob.stale = false ∧ ob.lastUpdateSlot = s.slot ∧ res.lastUpdateSlot = s.slot ∧
        ∃ p removed, price = .ok p ∧ removedAllowed res p amount = .ok removed ∧
          ob.borrowedValue ≤ ob.allowedBorrowValue - removed) := by
  unfold withdrawCheck at h
  by_cases hb : ob.borrows = []
  · exact Or.inl hb
  · simp only [hb, ite_false] at h; unfold_ok h
    obtain ⟨⟨h1, h2⟩, h3, p, hp, removed, hr, h4⟩ := h
    exact Or.inr ⟨h1, h2, h3, p, removed, hp, hr, h4⟩

theorem withdrawObligationCollateral_eq_ok {s s' : State} {signer : Wallet} {o : ObligationId}
    {r : ReserveId} {dst : Wallet} {amount : Nat} {price : Except Failure Nat}
    (h : withdrawObligationCollateral s signer o r dst amount price = .ok s') :
    ∃ ob res v d c, s.obligation o = some ob ∧ signer = ob.owner ∧ s.reserve r = some res ∧
      res.lendingMarket = ob.lendingMarket ∧ s.shareVault o r = some v ∧ 0 < amount ∧
      lookup ob.deposits r = some d ∧ amount ≤ d ∧
      withdrawCheck s ob res amount price = .ok () ∧
      (if d - amount = 0 then v else amount) ≤ v ∧ s.ata dst (.share r) = some c ∧
      c + (if d - amount = 0 then v else amount) < u64Limit ∧
      s' = setObligation (setShareVault (setAta s dst (.share r)
          (some (c + if d - amount = 0 then v else amount))) o r
          (if d - amount = 0 then none else some (v - amount))) o (some { ob with
        deposits := updateEntry ob.deposits r (d - amount), stale := true }) := by
  unfold withdrawObligationCollateral at h; unfold_ok h
  obtain ⟨ob, hob, h1, res, hr, h2, v, hv, h0, d, hd, h3, u, hw, h4, _, ⟨c, hc, h5, rfl⟩, rfl⟩ := h
  exact ⟨ob, res, v, d, c, hob, h1, hr, h2, hv, h0, hd, h3, hw, h4, hc, h5, rfl⟩

theorem borrowObligationLiquidity_eq_ok {s s' : State} {signer : Wallet} {o : ObligationId}
    {r : ReserveId} {dst : Wallet} {amount : Nat} {price : Except Failure Nat}
    (h : borrowObligationLiquidity s signer o r dst amount price = .ok s') :
    ∃ ob res p bv sa borrows c, s.obligation o = some ob ∧ signer = ob.owner ∧
      s.reserve r = some res ∧ res.lendingMarket = ob.lendingMarket ∧ 0 < amount ∧
      ob.stale = false ∧ ob.lastUpdateSlot = s.slot ∧ res.lastUpdateSlot = s.slot ∧
      price = .ok p ∧ marketValue amount res.liquidityDecimals p .up = .ok bv ∧
      ob.borrowedValue + bv < u128Limit ∧ ob.borrowedValue + bv ≤ ob.allowedBorrowValue ∧
      amount ≤ res.availableLiquidity ∧
      mulDivCeil amount fixedPointScale res.borrowAccumulationFactor = .ok sa ∧
      res.borrowedPrincipal + sa < u128Limit ∧ upsert ob.borrows r = .ok borrows ∧
      (lookup borrows r).getD 0 + sa < u128Limit ∧ amount ≤ res.vault ∧
      s.ata dst res.liquidityMint = some c ∧ c + amount < u64Limit ∧
      s' = setObligation (setReserve (setAta s dst res.liquidityMint (some (c + amount))) r
          (some { res with
            borrowedPrincipal := res.borrowedPrincipal + sa,
            availableLiquidity := res.availableLiquidity - amount,
            vault := res.vault - amount })) o
        (some { ob with borrows := setEntry borrows r ((lookup borrows r).getD 0 + sa), stale := true }) := by
  unfold borrowObligationLiquidity at h; unfold_ok h
  obtain ⟨ob, hob, h1, res, hr, h2, h0, ⟨h3, h4⟩, h5, p, hp, bv, hbv, _, ⟨h6, rfl⟩, h7, h8, sa,
    hsa, _, ⟨h9, rfl⟩, borrows, hbo, _, ⟨h10, rfl⟩, h11, _, ⟨c, hc, h12, rfl⟩, rfl⟩ := h
  exact ⟨ob, res, p, bv, sa, borrows, c, hob, h1, hr, h2, h0, h3, h4, h5, hp, hbv, h6, h7, h8, hsa,
    h9, hbo, h10, h11, hc, h12, rfl⟩

theorem repayObligationLiquidity_eq_ok {s s' : State} {signer : Wallet} {o : ObligationId}
    {r : ReserveId} {amount : Nat} (h : repayObligationLiquidity s signer o r amount = .ok s') :
    ∃ ob res principal debt scaled b, s.obligation o = some ob ∧ s.reserve r = some res ∧
      res.lendingMarket = ob.lendingMarket ∧ 0 < amount ∧ res.lastUpdateSlot = s.slot ∧
      lookup ob.borrows r = some principal ∧
      mulDivCeil principal res.borrowAccumulationFactor fixedPointScale = .ok debt ∧
      debt < u64Limit ∧ 0 < min amount debt ∧
      mulDivFloor (min amount debt) fixedPointScale res.borrowAccumulationFactor = .ok scaled ∧
      min scaled principal ≤ res.borrowedPrincipal ∧
      res.availableLiquidity + min amount debt < u64Limit ∧
      s.ata signer res.liquidityMint = some b ∧ min amount debt ≤ b ∧
      res.vault + min amount debt < u64Limit ∧
      s' = setObligation (setReserve (setAta s signer res.liquidityMint
          (some (b - min amount debt))) r (some { res with
            borrowedPrincipal := res.borrowedPrincipal - min scaled principal,
            availableLiquidity := res.availableLiquidity + min amount debt,
            vault := res.vault + min amount debt })) o
        (some { ob with
          borrows := updateEntry ob.borrows r (principal - min scaled principal), stale := true }) := by
  unfold repayObligationLiquidity at h; unfold_ok h
  obtain ⟨ob, hob, res, hr, h1, h0, h2, principal, hp, debt, hd, _, ⟨h3, rfl⟩, h4, scaled, hsc,
    _, ⟨h5, rfl⟩, _, ⟨h6, rfl⟩, _, ⟨b, hb, hle, rfl⟩, h7, rfl⟩ := h
  exact ⟨ob, res, principal, debt, scaled, b, hob, hr, h1, h0, h2, hp, hd, h3, h4, hsc, h5, h6, hb,
    hle, h7, rfl⟩

theorem liquidateObligation_eq_ok {s s' : State} {signer : Wallet} {o : ObligationId}
    {rr cr : ReserveId} {dst : Wallet} {amount : Nat} {repayPrice collateralPrice : Except Failure Nat}
    (h : liquidateObligation s signer o rr cr dst amount repayPrice collateralPrice = .ok s') :
    ∃ ob rres cres v rp cp principal deposited m seized scaled b c,
      s.obligation o = some ob ∧ s.reserve rr = some rres ∧ rres.lendingMarket = ob.lendingMarket ∧
      s.reserve cr = some cres ∧ cres.lendingMarket = ob.lendingMarket ∧
      s.shareVault o cr = some v ∧ 0 < amount ∧ ob.stale = false ∧ ob.lastUpdateSlot = s.slot ∧
      rres.lastUpdateSlot = s.slot ∧ cres.lastUpdateSlot = s.slot ∧
      ob.unhealthyBorrowValue < ob.borrowedValue ∧
      repayPrice = .ok rp ∧ collateralPrice = .ok cp ∧
      lookup ob.borrows rr = some principal ∧ lookup ob.deposits cr = some deposited ∧
      maxRepay rres principal = .ok m ∧ 0 < min amount m ∧
      seizeShares rres cres rp cp (min amount m) = .ok seized ∧ 0 < seized ∧ seized ≤ deposited ∧
      mulDivFloor (min amount m) fixedPointScale rres.borrowAccumulationFactor = .ok scaled ∧
      min scaled principal ≤ rres.borrowedPrincipal ∧
      rres.availableLiquidity + min amount m < u64Limit ∧
      s.ata signer rres.liquidityMint = some b ∧ min amount m ≤ b ∧
      rres.vault + min amount m < u64Limit ∧
      (if deposited - seized = 0 then v else seized) ≤ v ∧
      (setAta s signer rres.liquidityMint (some (b - min amount m))).ata dst (.share cr) = some c ∧
      c + (if deposited - seized = 0 then v else seized) < u64Limit ∧
      s' = setObligation (setShareVault (setAta (setReserve (setAta s signer rres.liquidityMint
            (some (b - min amount m))) rr (some { rres with
              borrowedPrincipal := rres.borrowedPrincipal - min scaled principal,
              availableLiquidity := rres.availableLiquidity + min amount m,
              vault := rres.vault + min amount m })) dst (.share cr)
            (some (c + if deposited - seized = 0 then v else seized))) o cr
          (if deposited - seized = 0 then none else some (v - seized))) o
        (some { ob with
          borrows := updateEntry ob.borrows rr (principal - min scaled principal),
          deposits := updateEntry ob.deposits cr (deposited - seized), stale := true }) := by
  unfold liquidateObligation at h; unfold_ok h
  obtain ⟨ob, hob, rres, hrr, h1, cres, hcr, h2, v, hv, h0, ⟨h3, h4⟩, h5, h6, h7, rp, hrp, cp,
    hcp, principal, hp, deposited, hd, m, hm, h8, seized, hs, h9, h10, scaled, hsc, _, ⟨h11, rfl⟩,
    _, ⟨h12, rfl⟩, _, ⟨b, hb, hle, rfl⟩, h13, h14, _, ⟨c, hc, h15, rfl⟩, rfl⟩ := h
  exact ⟨ob, rres, cres, v, rp, cp, principal, deposited, m, seized, scaled, b, c, hob, hrr, h1, hcr,
    h2, hv, h0, h3, h4, h5, h6, h7, hrp, hcp, hp, hd, hm, h8, hs, h9, h10, hsc, h11, h12, hb, hle,
    h13, h14, hc, h15, rfl⟩

/-! ## Outside the program -/

theorem transfer_eq_ok {s s' : State} {src dst : Wallet} {t : Token} {a : Nat}
    (h : transfer s src dst t a = .ok s') :
    src ≠ dst ∧ ∃ b c, s.ata src t = some b ∧ a ≤ b ∧ s.ata dst t = some c ∧ c + a < u64Limit ∧
      s' = setAta (setAta s src t (some (b - a))) dst t (some (c + a)) := by
  unfold transfer at h; unfold_ok h
  obtain ⟨hne, _, ⟨b, hb, hle, rfl⟩, c, hc, hlt, rfl⟩ := h
  simp only [setAta_ata, Ne.symm hne, false_and, ite_false] at hc
  exact ⟨hne, b, c, hb, hle, hc, hlt, rfl⟩

theorem donateReserve_eq_ok {s s' : State} {src : Wallet} {r : ReserveId} {a : Nat}
    (h : donateReserve s src r a = .ok s') :
    ∃ res b, s.reserve r = some res ∧ s.ata src res.liquidityMint = some b ∧ a ≤ b ∧
      s' = setReserve (setAta s src res.liquidityMint (some (b - a))) r
        (some { res with vault := res.vault + a }) := by
  unfold donateReserve at h; unfold_ok h
  obtain ⟨res, hr, _, ⟨b, hb, hle, rfl⟩, -, rfl⟩ := h
  exact ⟨res, b, hr, hb, hle, rfl⟩

theorem donateShareVault_eq_ok {s s' : State} {src : Wallet} {o : ObligationId} {r : ReserveId}
    {a : Nat} (h : donateShareVault s src o r a = .ok s') :
    ∃ v b, s.shareVault o r = some v ∧ s.ata src (.share r) = some b ∧ a ≤ b ∧
      s' = setShareVault (setAta s src (.share r) (some (b - a))) o r (some (v + a)) := by
  unfold donateShareVault at h; unfold_ok h
  obtain ⟨v, hv, _, ⟨b, hb, hle, rfl⟩, -, rfl⟩ := h
  exact ⟨v, b, hv, hb, hle, rfl⟩

theorem createAta_eq_ok {s s' : State} {w : Wallet} {t : Token} (h : createAta s w t = .ok s') :
    s.ata w t = none ∧ s' = setAta s w t (some 0) := by
  unfold createAta at h; unfold_ok h
  obtain ⟨h1, rfl⟩ := h
  exact ⟨h1, rfl⟩

theorem closeAta_eq_ok {s s' : State} {w : Wallet} {t : Token} (h : closeAta s w t = .ok s') :
    s.ata w t = some 0 ∧ s' = setAta s w t none := by
  unfold closeAta at h; unfold_ok h
  obtain ⟨h1, rfl⟩ := h
  exact ⟨h1, rfl⟩

end Lending
