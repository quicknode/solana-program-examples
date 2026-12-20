import Lending.Proofs.Safety

/-!
# What each handler guarantees, with the real formulas

* Shares: `depositShares_value` (a deposit never mints shares worth more than the deposit at the
  current rate) and `deposit_then_redeem` (depositing `d`, then redeeming every share it minted,
  pays back at most `d`).
* `borrow_within_limit`: a borrow fits under the allowance as the program values it, never pays
  more than `available_liquidity`, and adds at least the amount paid out to the debt.
* `withdraw_within_limit` and `allowedOf_split`: a withdrawal leaves the borrowed value under the
  allowance less what the withdrawn shares backed, rounded up, which is at least what they backed
  in a refresh.
* `liquidate_bounds`: a liquidation happens only when `borrowed_value > unhealthy_borrow_value`,
  repays at most `close_factor` of the debt, and seizes shares worth at most the repayment plus the
  bonus.
* `repay_bounds`: a repayment never lowers the debt by more than it pays, pays at most the debt,
  and paying the whole debt closes the entry.
* `utilizationBps_le` and `aprBps_bounds`: utilization is at most 10000 bps and the annual rate
  stays between the minimum and maximum rates.
-/

namespace Lending

/-! ## Rounding -/

/-- Flooring a sum loses at most the rounding up of one part. -/
theorem floor_add_le {x y c q : Nat} (hq : 0 < q) :
    (x + y) * c / q ≤ x * c / q + (y * c + (q - 1)) / q := by
  rw [Nat.add_mul]
  have h1 := Nat.div_add_mod (x * c) q
  have h2 := Nat.mod_lt (x * c) hq
  calc (x * c + y * c) / q = (x * c % q + y * c + q * (x * c / q)) / q := by congr 1; omega
    _ = (x * c % q + y * c) / q + x * c / q := Nat.add_mul_div_left _ _ hq
    _ ≤ (y * c + (q - 1)) / q + x * c / q :=
        Nat.add_le_add_right (Nat.div_le_div_right (by omega)) _
    _ = _ := Nat.add_comm _ _

theorem floor_mono {x y c q : Nat} (h : x ≤ y) : x * c / q ≤ y * c / q :=
  Nat.div_le_div_right (Nat.mul_le_mul_right c h)

/-- One floored step applied to `x + y`, where `x` is itself floored and `y` rounded up. -/
theorem floor_step {a x y c q : Nat} (hq : 0 < q) (h : a ≤ x + y) :
    a * c / q ≤ x * c / q + (y * c + (q - 1)) / q :=
  Nat.le_trans (floor_mono h) (floor_add_le hq)

/-- The ceiling of `x / d` where `x ≤ y * d` is at most `y`. -/
theorem ceil_le_of_le_mul {x y d : Nat} (hd : 0 < d) (h : x ≤ y * d) : (x + (d - 1)) / d ≤ y := by
  have : (x + (d - 1)) / d < y + 1 :=
    (Nat.div_lt_iff_lt_mul hd).2 (by rw [Nat.add_mul, Nat.one_mul]; omega)
  omega

/-! ## Shares -/

theorem sharesFor_eq_ok {res : Reserve} {amount total shares : Nat}
    (h : res.sharesFor amount total = .ok shares) :
    (res.shareMintSupply = 0 ∧ total = 0 ∧ shares + minimumShares = amount) ∨
      (0 < total ∧ shares = amount * res.totalShares / total) := by
  unfold Reserve.sharesFor at h
  split at h
  · rename_i hb
    split at h
    · simp only [pure_eq_ok] at h; left; exact ⟨hb.1, hb.2, by omega⟩
    · simp at h
  · obtain ⟨h0, -, rfl⟩ := mulDivFloor_eq_ok.mp h
    exact Or.inr ⟨h0, rfl⟩

/-- **A deposit never mints shares worth more than the deposit** at the reserve's current rate
of `total_liquidity` per `total_shares`: `shares * total_liquidity <= amount * total_shares`. The
first deposit into an empty reserve mints `amount - MINIMUM_SHARES`. -/
theorem depositShares_value {res : Reserve} {amount shares : Nat}
    (h : res.depositShares amount = .ok shares) :
    ∃ total, res.totalLiquidity = .ok total ∧ 0 < shares ∧
      shares * total ≤ amount * res.totalShares ∧
      (total = 0 → res.shareMintSupply = 0 ∧ shares + minimumShares = amount) := by
  unfold Reserve.depositShares at h
  simp only [bind_eq_ok, require_eq_ok, checkU64_eq_ok, exists_const] at h
  obtain ⟨total, ht, a, hsh, hpos, -, rfl⟩ := h
  refine ⟨total, ht, hpos, ?_, ?_⟩
  · rcases sharesFor_eq_ok hsh with ⟨-, rfl, -⟩ | ⟨-, rfl⟩
    · simp
    · exact Nat.div_mul_le_self _ _
  · intro h0
    rcases sharesFor_eq_ok hsh with ⟨h1, -, h2⟩ | ⟨h1, -⟩
    · exact ⟨h1, h2⟩
    · omega

/-- Redeeming, from a reserve that just took a deposit of `d` for `shares`, those shares pays at
most `d`. -/
theorem redeem_after_deposit_le {res res' : Reserve} {d shares out : Nat}
    (hd : res.depositShares d = .ok shares)
    (ha : res'.availableLiquidity = res.availableLiquidity + d)
    (hs : res'.shareMintSupply = res.shareMintSupply + shares)
    (hp : res'.borrowedPrincipal = res.borrowedPrincipal)
    (hf : res'.borrowAccumulationFactor = res.borrowAccumulationFactor)
    (hfee : res'.accumulatedProgramFees = res.accumulatedProgramFees)
    (hr : res'.redeemAmount shares = .ok out) : out ≤ d := by
  obtain ⟨total, ht, -, hle, -⟩ := depositShares_value hd
  obtain ⟨hfl, rfl⟩ := totalLiquidity_eq_ok ht
  unfold Reserve.redeemAmount at hr
  simp only [bind_eq_ok, require_eq_ok, checkU64_eq_ok, exists_const] at hr
  obtain ⟨-, total', ht', a, ha', -, rfl⟩ := hr
  obtain ⟨-, rfl⟩ := totalLiquidity_eq_ok ht'
  obtain ⟨-, -, rfl⟩ := mulDivFloor_eq_ok.mp ha'
  rw [ha, hp, hf, hfee]
  have hts : res'.totalShares = res.totalShares + shares := by
    unfold Reserve.totalShares; omega
  rw [hts]
  apply Nat.div_le_of_le_mul
  have e1 : res.availableLiquidity + d + debtOf res.borrowedPrincipal res.borrowAccumulationFactor -
      res.accumulatedProgramFees =
      (res.availableLiquidity + debtOf res.borrowedPrincipal res.borrowAccumulationFactor -
        res.accumulatedProgramFees) + d := by omega
  rw [e1, Nat.mul_add, Nat.add_mul, Nat.mul_comm (res.totalShares) d, Nat.mul_comm shares d]
  omega

/-- **Depositing then redeeming never gains**: if `deposit_reserve_liquidity` of `amount` is
followed by `redeem_reserve_collateral` of every share it minted, the redemption pays at most
`amount` (`redeemReserveCollateral_eq_ok`: it pays exactly `redeemAmount`). -/
theorem deposit_then_redeem {s s1 s2 : State} {signer dst w : Wallet} {r : ReserveId}
    {amount : Nat} {res res1 : Reserve} (hres : s.reserve r = some res)
    (h1 : depositReserveLiquidity s signer r dst amount = .ok s1) (hres1 : s1.reserve r = some res1)
    (h2 : redeemReserveCollateral s1 dst r w (res1.shareMintSupply - res.shareMintSupply) = .ok s2) :
    ∃ out, res1.redeemAmount (res1.shareMintSupply - res.shareMintSupply) = .ok out ∧
      out ≤ amount := by
  obtain ⟨res0, shares, b, c, hr0, -, -, hds, -, -, -, -, -, -, -, rfl⟩ :=
    depositReserveLiquidity_eq_ok h1
  rw [hres] at hr0; cases hr0
  simp only [setReserve_reserve, ite_true, Option.some.injEq] at hres1
  subst hres1
  obtain ⟨res2, out, b2, c2, hr2, -, -, hra, -⟩ := redeemReserveCollateral_eq_ok h2
  simp only [setReserve_reserve, setAta_reserve, ite_true, Option.some.injEq] at hr2
  subst hr2
  refine ⟨out, hra, ?_⟩
  simp only [Nat.add_sub_cancel_left] at hra
  refine redeem_after_deposit_le hds ?_ ?_ ?_ ?_ ?_ hra <;> rfl

/-! ## Borrow -/

/-- **A borrow stays within the limit**: it succeeds only on an obligation refreshed this slot,
when the cached `borrowed_value` plus the borrow's value (rounded up, as the program computes it)
is at most `allowed_borrow_value`, and when the reserve has `available_liquidity` for it. It pays
exactly `amount` to the destination, and both the obligation's entry and the reserve's debt grow
by at least `amount`. -/
theorem borrow_within_limit {s s' : State} {signer : Wallet} {o : ObligationId} {r : ReserveId}
    {dst : Wallet} {amount : Nat} {price : Except Failure Nat}
    (h : borrowObligationLiquidity s signer o r dst amount price = .ok s') :
    ∃ ob res p, s.obligation o = some ob ∧ s.reserve r = some res ∧ price = .ok p ∧
      ob.stale = false ∧ ob.lastUpdateSlot = s.slot ∧ res.lastUpdateSlot = s.slot ∧
      ob.borrowedValue +
          (amount * p + (10 ^ res.liquidityDecimals - 1)) / 10 ^ res.liquidityDecimals ≤
        ob.allowedBorrowValue ∧
      amount ≤ res.availableLiquidity ∧
      (s'.ata dst res.liquidityMint).getD 0 = (s.ata dst res.liquidityMint).getD 0 + amount ∧
      ∀ res' ob', s'.reserve r = some res' → s'.obligation o = some ob' →
        res'.availableLiquidity = res.availableLiquidity - amount ∧
        debtOf res.borrowedPrincipal res.borrowAccumulationFactor + amount ≤
          debtOf res'.borrowedPrincipal res'.borrowAccumulationFactor ∧
        debtOf ((lookup ob.borrows r).getD 0) res.borrowAccumulationFactor + amount ≤
          debtOf ((lookup ob'.borrows r).getD 0) res'.borrowAccumulationFactor := by
  obtain ⟨ob, res, p, bv, sa, borrows, c, hob, -, hr, -, -, hst, hsl, hrs, hp, hbv, -, hle, hav,
    hsa, -, hbo, -, -, hc, -, rfl⟩ := borrowObligationLiquidity_eq_ok h
  obtain ⟨-, -, -, rfl⟩ := marketValue_up_eq_ok.mp hbv
  obtain ⟨hf0, -, -, rfl⟩ := mulDivCeil_eq_ok.mp hsa
  have hl := (upsert_eq_ok hbo).1
  have hs : (lookup borrows r).isSome := by simp [hl r]
  refine ⟨ob, res, p, hob, hr, hp, hst, hsl, hrs, hle, hav, by simp [hc, setAta_ata], ?_⟩
  intro res' ob' h1 h2
  simp only [setObligation_reserve, setReserve_reserve, setAta_reserve, ite_true,
    Option.some.injEq] at h1
  simp only [setObligation_obligation, ite_true, Option.some.injEq] at h2
  subst h1 h2
  refine ⟨rfl, debtOf_borrow (p := res.borrowedPrincipal) (a := amount) hf0, ?_⟩
  have e1 : ∀ x, lookup (setEntry borrows r x) r = some x := fun x => by
    rw [lookup_setEntry, ite_eq_left ⟨rfl, hs⟩]
  have e2 : (lookup borrows r).getD 0 = (lookup ob.borrows r).getD 0 := by
    rw [hl r, ite_eq_left rfl]; rfl
  rw [e1, Option.getD_some, e2]
  exact debtOf_borrow (p := (lookup ob.borrows r).getD 0) (a := amount) hf0

/-! ## Withdraw -/

/-- The allowance `refresh_obligation` gives `shares` of a reserve with total liquidity `T`,
total shares `TS`, price `p`, decimals divisor `D` and loan-to-value `ltv`: every step floored. -/
def allowedOf (T TS p D ltv shares : Nat) : Nat :=
  shares * T / TS * p / D * ltv / bpsDenominator

/-- The allowance `withdraw_obligation_collateral` removes for `shares`: every step rounded up. -/
def removedOf (T TS p D ltv shares : Nat) : Nat :=
  (((shares * T + (TS - 1)) / TS * p + (D - 1)) / D * ltv + (bpsDenominator - 1)) / bpsDenominator

/-- **What a withdrawal removes covers what the shares backed**: the allowance of `d` shares is at
most the allowance of the `d - a` left plus what the withdrawal check removes for `a`. So a
refresh after the withdrawal, at the same prices and reserve state, still finds the borrowed
value within the allowance. -/
theorem allowedOf_split {T TS p D ltv d a : Nat} (hts : 0 < TS) (hD : 0 < D) (ha : a ≤ d) :
    allowedOf T TS p D ltv d ≤ allowedOf T TS p D ltv (d - a) + removedOf T TS p D ltv a := by
  unfold allowedOf removedOf
  have h1 : d * T / TS ≤ (d - a) * T / TS + (a * T + (TS - 1)) / TS := by
    have := floor_add_le (x := d - a) (y := a) (c := T) hts
    rwa [Nat.sub_add_cancel ha] at this
  have h2 := floor_step (c := p) hD h1
  exact floor_step (c := ltv) bpsDenominator_pos h2

theorem removedAllowed_eq_ok {res : Reserve} {p shares removed : Nat}
    (h : removedAllowed res p shares = .ok removed) :
    ∃ T, res.totalLiquidity = .ok T ∧
      removed = removedOf T res.totalShares p (10 ^ res.liquidityDecimals)
        res.config.loanToValueBps shares := by
  unfold removedAllowed at h
  simp only [bind_eq_ok, checkU64_eq_ok] at h
  obtain ⟨T, hT, l, hl, l', ⟨-, rfl⟩, v, hv, hr⟩ := h
  obtain ⟨-, -, -, rfl⟩ := mulDivCeil_eq_ok.mp hl
  obtain ⟨-, -, -, rfl⟩ := marketValue_up_eq_ok.mp hv
  obtain ⟨-, -, -, rfl⟩ := mulDivCeil_eq_ok.mp hr
  exact ⟨T, hT, rfl⟩

/-- **A withdrawal leaves the obligation within its borrow limit**: it takes at most the shares
deposited, and when the obligation has any borrow, it succeeds only on an obligation and reserve
refreshed this slot, when the cached `borrowed_value` is at most `allowed_borrow_value` less
`removedOf` the withdrawn shares (a `saturating_sub`, every step of `removedOf` rounded up). -/
theorem withdraw_within_limit {s s' : State} {signer : Wallet} {o : ObligationId} {r : ReserveId}
    {dst : Wallet} {amount : Nat} {price : Except Failure Nat}
    (h : withdrawObligationCollateral s signer o r dst amount price = .ok s') :
    ∃ ob d, s.obligation o = some ob ∧ lookup ob.deposits r = some d ∧ 0 < amount ∧ amount ≤ d ∧
      (ob.borrows = [] ∨
        (ob.stale = false ∧ ob.lastUpdateSlot = s.slot ∧
          ∃ res p T, s.reserve r = some res ∧ res.lastUpdateSlot = s.slot ∧ price = .ok p ∧
            res.totalLiquidity = .ok T ∧
            ob.borrowedValue ≤ ob.allowedBorrowValue -
              removedOf T res.totalShares p (10 ^ res.liquidityDecimals)
                res.config.loanToValueBps amount)) := by
  obtain ⟨ob, res, v, d, c, hob, -, hr, -, -, h0, hd, hle, hw, -⟩ :=
    withdrawObligationCollateral_eq_ok h
  refine ⟨ob, d, hob, hd, h0, hle, ?_⟩
  rcases withdrawCheck_eq_ok hw with hb | ⟨hst, hsl, hrs, p, removed, hp, hra, hbv⟩
  · exact Or.inl hb
  · obtain ⟨T, hT, rfl⟩ := removedAllowed_eq_ok hra
    exact Or.inr ⟨hst, hsl, res, p, T, hr, hrs, hp, hT, hbv⟩

/-! ## Liquidate -/

theorem seizeShares_le {rr cr : Reserve} {rp cp repay seized : Nat}
    (h : seizeShares rr cr rp cp repay = .ok seized) :
    ∃ T, cr.totalLiquidity = .ok T ∧
      seized * max T 1 * cp * 10 ^ rr.liquidityDecimals * bpsDenominator ≤
        repay * rp * (bpsDenominator + cr.config.liquidationBonusBps) * cr.totalShares *
          10 ^ cr.liquidityDecimals := by
  unfold seizeShares at h
  simp only [bind_eq_ok, checkU128_eq_ok, checkU64_eq_ok] at h
  obtain ⟨rv, hrv, bv, hbv, sv, ⟨-, rfl⟩, sl, hsl, T, hT, sh, hsh, -, rfl⟩ := h
  refine ⟨T, hT, ?_⟩
  obtain ⟨-, -, rfl⟩ := marketValue_down_eq_ok.mp hrv
  obtain ⟨-, -, rfl⟩ := mulDivFloor_eq_ok.mp hbv
  obtain ⟨-, -, -, -, rfl⟩ := valueToAmount_down_eq_ok.mp hsl
  obtain ⟨-, -, rfl⟩ := mulDivFloor_eq_ok.mp hsh
  -- Name the pieces.
  generalize hPr : 10 ^ rr.liquidityDecimals = Pr
  generalize hPc : 10 ^ cr.liquidityDecimals = Pc
  generalize hRV : repay * rp / Pr = RV
  generalize hB : cr.config.liquidationBonusBps = B
  generalize hTS : cr.totalShares = TS
  generalize hM : max T 1 = M
  have e4 : RV * Pr ≤ repay * rp := hRV ▸ Nat.div_mul_le_self _ _
  have e3 : (RV + RV * B / bpsDenominator) * bpsDenominator ≤ RV * (bpsDenominator + B) := by
    rw [Nat.add_mul, Nat.mul_add]
    exact Nat.add_le_add_left (Nat.div_mul_le_self _ _) _
  generalize hSV : RV + RV * B / bpsDenominator = SV at e3
  have e2 : SV * Pc / cp * cp ≤ SV * Pc := Nat.div_mul_le_self _ _
  generalize hSL : SV * Pc / cp = SL at e2
  have e1 : SL * TS / M * M ≤ SL * TS := Nat.div_mul_le_self _ _
  generalize SL * TS / M = SH at e1
  calc SH * M * cp * Pr * bpsDenominator
      ≤ SL * TS * cp * Pr * bpsDenominator :=
        Nat.mul_le_mul_right _ (Nat.mul_le_mul_right _ (Nat.mul_le_mul_right _ e1))
    _ = SL * cp * (TS * Pr * bpsDenominator) := by ac_rfl
    _ ≤ SV * Pc * (TS * Pr * bpsDenominator) := Nat.mul_le_mul_right _ e2
    _ = SV * bpsDenominator * (Pc * TS * Pr) := by ac_rfl
    _ ≤ RV * (bpsDenominator + B) * (Pc * TS * Pr) := Nat.mul_le_mul_right _ e3
    _ = RV * Pr * ((bpsDenominator + B) * TS * Pc) := by ac_rfl
    _ ≤ repay * rp * ((bpsDenominator + B) * TS * Pc) := Nat.mul_le_mul_right _ e4
    _ = repay * rp * (bpsDenominator + B) * TS * Pc := by ac_rfl

/-- **A liquidation is bounded**: it succeeds only on an obligation refreshed this slot with
`borrowed_value > unhealthy_borrow_value`; it repays `min amount m`, where `m` is the borrow's debt
times `close_factor_bps / 10000`, rounded down; and the `seized` shares it takes off the
obligation's entry are worth at most the repayment plus the liquidation bonus:
`seized * max(T, 1) * cp * 10^dr * 10000 <= repaid * rp * (10000 + bonus) * TS * 10^dc`, with `T`
and `TS` the collateral reserve's `total_liquidity` and `total_shares`, `rp` and `cp` the two
prices, and `dr` and `dc` the two reserves' decimals. Every rounding step works against the
liquidator, so the bound has no slack term. -/
theorem liquidate_bounds {s s' : State} {signer : Wallet} {o : ObligationId} {rr cr : ReserveId}
    {dst : Wallet} {amount : Nat} {repayPrice collateralPrice : Except Failure Nat}
    (h : liquidateObligation s signer o rr cr dst amount repayPrice collateralPrice = .ok s') :
    ∃ ob rres cres rp cp principal deposited seized T,
      s.obligation o = some ob ∧ s.reserve rr = some rres ∧ s.reserve cr = some cres ∧
      repayPrice = .ok rp ∧ collateralPrice = .ok cp ∧
      ob.stale = false ∧ ob.lastUpdateSlot = s.slot ∧
      ob.unhealthyBorrowValue < ob.borrowedValue ∧
      lookup ob.borrows rr = some principal ∧ lookup ob.deposits cr = some deposited ∧
      0 < min amount (debtOf principal rres.borrowAccumulationFactor *
        rres.config.closeFactorBps / bpsDenominator) ∧
      0 < seized ∧ seized ≤ deposited ∧
      cres.totalLiquidity = .ok T ∧
      seized * max T 1 * cp * 10 ^ rres.liquidityDecimals * bpsDenominator ≤
        min amount (debtOf principal rres.borrowAccumulationFactor *
            rres.config.closeFactorBps / bpsDenominator) *
          rp * (bpsDenominator + cres.config.liquidationBonusBps) * cres.totalShares *
          10 ^ cres.liquidityDecimals := by
  obtain ⟨ob, rres, cres, v, rp, cp, principal, deposited, m, seized, scaled, b, c, hob, hrr, -,
    hcr, -, hv, h0, hst, hsl, -, -, hun, hrp, hcp, hp, hd, hm, hpos, hs, hs0, hsd, -, -, -, -, -,
    -, -, -, -, -, rfl⟩ := liquidateObligation_eq_ok h
  unfold maxRepay at hm
  simp only [bind_eq_ok, checkU64_eq_ok] at hm
  obtain ⟨d, hd1, d', ⟨-, rfl⟩, m', hm', -, rfl⟩ := hm
  obtain ⟨-, -, -, rfl⟩ := mulDivCeil_eq_ok.mp hd1
  obtain ⟨-, -, rfl⟩ := mulDivFloor_eq_ok.mp hm'
  obtain ⟨T, hT, hbound⟩ := seizeShares_le hs
  exact ⟨ob, rres, cres, rp, cp, principal, deposited, seized, T, hob, hrr, hcr, hrp, hcp, hst, hsl,
    hun, hp, hd, hpos, hs0, hsd, hT, hbound⟩

/-! ## Repay -/

/-- Taking `m ≤ p` off the entry for `r` (principal `p`) leaves the entry at `p - m`, or removes
it at 0. -/
theorem lookup_take {l : List (ReserveId × Nat)} {r : ReserveId} {p m : Nat} (hk : Keyed l)
    (hp : lookup l r = some p) :
    (lookup (updateEntry l r (p - m)) r).getD 0 = p - m := by
  rw [lookup_updateEntry hk (by simp [hp])]
  by_cases hz : p - m = 0
  · rw [ite_eq_left rfl, ite_eq_left hz, hz]; rfl
  · rw [ite_eq_left rfl, ite_eq_right hz]; rfl

theorem lookup_take_all {l : List (ReserveId × Nat)} {r : ReserveId} {p q : Nat} (hk : Keyed l)
    (hp : lookup l r = some p) (hq : p ≤ q) : lookup (updateEntry l r (p - min q p)) r = none := by
  rw [lookup_updateEntry hk (by simp [hp]), Nat.min_eq_right hq, Nat.sub_self]
  simp

/-- **A repayment is bounded**: it pays `min amount debt`, where `debt` is the borrow's current
debt (principal times factor, rounded up), so an overpayment is capped; the debt it removes, from
the entry and from the reserve, is at most what it pays; and paying the whole debt removes the
entry. -/
theorem repay_bounds {W : Nat} {s s' : State} (hinv : Inv W s) {signer : Wallet}
    {o : ObligationId} {r : ReserveId} {amount : Nat}
    (h : repayObligationLiquidity s signer o r amount = .ok s') :
    ∃ ob res principal debt, s.obligation o = some ob ∧ s.reserve r = some res ∧
      lookup ob.borrows r = some principal ∧
      debt = debtOf principal res.borrowAccumulationFactor ∧
      (s.ata signer res.liquidityMint).getD 0 =
        (s'.ata signer res.liquidityMint).getD 0 + min amount debt ∧
      ∀ res' ob', s'.reserve r = some res' → s'.obligation o = some ob' →
        res'.availableLiquidity = res.availableLiquidity + min amount debt ∧
        debt ≤ debtOf ((lookup ob'.borrows r).getD 0) res.borrowAccumulationFactor +
          min amount debt ∧
        debtOf res.borrowedPrincipal res.borrowAccumulationFactor ≤
          debtOf res'.borrowedPrincipal res'.borrowAccumulationFactor + min amount debt ∧
        (debt ≤ amount → lookup ob'.borrows r = none) := by
  obtain ⟨ob, res, principal, debt, scaled, b, hob, hr, -, -, -, hp, hdebt, -, -, hsc, hle, -, hb,
    hleb, -, rfl⟩ := repayObligationLiquidity_eq_ok h
  have hd : debt = debtOf principal res.borrowAccumulationFactor :=
    (mulDivCeil_eq_ok.mp hdebt).2.2.2
  obtain ⟨hf0, -, hsc'⟩ := mulDivFloor_eq_ok.mp hsc
  have hk := (hinv.obligations o ob hob).borrowsKeyed
  have hm : min scaled principal * res.borrowAccumulationFactor ≤
      min amount debt * fixedPointScale := by
    rw [hsc']
    exact Nat.le_trans (Nat.mul_le_mul_right _ (Nat.min_le_left _ _)) scaled_mul_le
  refine ⟨ob, res, principal, debt, hob, hr, hp, hd, ?_, ?_⟩
  · simp only [setObligation_ata, setReserve_ata, setAta_ata, and_self, ite_true, hb,
      Option.getD_some]
    omega
  intro res' ob' h1 h2
  simp only [setObligation_reserve, setReserve_reserve, setAta_reserve, ite_true,
    Option.some.injEq] at h1
  simp only [setObligation_obligation, ite_true, Option.some.injEq] at h2
  subst h1 h2
  refine ⟨rfl, ?_, debtOf_repay hm hle, ?_⟩
  · show debt ≤ debtOf ((lookup (updateEntry ob.borrows r (principal - min scaled principal)) r).getD 0)
      res.borrowAccumulationFactor + min amount debt
    rw [lookup_take hk hp]
    have := debtOf_repay (p := principal) (f := res.borrowAccumulationFactor) hm
      (Nat.min_le_right _ _)
    rw [← hd] at this
    exact this
  · intro hfull
    show lookup (updateEntry ob.borrows r (principal - min scaled principal)) r = none
    apply lookup_take_all hk hp
    rw [hsc', Nat.min_eq_right hfull, Nat.le_div_iff_mul_le hf0, hd]
    exact le_ceil_mul fixedPointScale_pos

/-! ## The rate curve -/

/-- **Utilization is at most 100%**: `utilization_bps <= 10000` whenever it is computed. -/
theorem utilizationBps_le {res : Reserve} {u : Nat} (h : res.utilizationBps = .ok u) :
    u ≤ bpsDenominator := by
  unfold Reserve.utilizationBps at h
  simp only [bind_eq_ok] at h
  obtain ⟨g, hg, h⟩ := h
  have hg' := grossLiquidity_eq_ok hg
  split at h
  · simp only [pure_eq_ok] at h; subst h; exact Nat.zero_le _
  · rename_i hg0
    simp only [bind_eq_ok] at h
    obtain ⟨c, hc, h⟩ := h
    obtain ⟨-, -, -, hc'⟩ := currentBorrowedAmount_eq_ok.mp hc
    obtain ⟨-, -, -, rfl⟩ := mulDivCeil_eq_ok.mp h
    apply ceil_le_of_le_mul (by omega)
    rw [Nat.mul_comm bpsDenominator g]
    exact Nat.mul_le_mul_right _ (by omega)

/-- **The annual rate stays on the curve**: for a config `validate` accepts and a utilization of at
most 10000 bps, the rate is between `min_borrow_rate_bps` and `max_borrow_rate_bps`. -/
theorem aprBps_bounds {c : ReserveConfig} {u apr : Nat} (hv : c.Valid) (hu : u ≤ bpsDenominator)
    (h : c.aprBps u = .ok apr) : c.minBorrowRateBps ≤ apr ∧ apr ≤ c.maxBorrowRateBps := by
  obtain ⟨hr1, hr2⟩ := hv.2.2.2.2.2.2.2
  obtain ⟨ho1, ho2⟩ := hv.2.2.2.1
  unfold ReserveConfig.aprBps at h
  split at h
  · rename_i hle
    simp only [bind_eq_ok, checkedSub_eq_ok, checkU128_eq_ok] at h
    obtain ⟨range, ⟨-, rfl⟩, cl, hcl, -, rfl⟩ := h
    obtain ⟨h0, -, -, rfl⟩ := mulDivCeil_eq_ok.mp hcl
    have := ceil_le_of_le_mul h0 (Nat.mul_le_mul_left (c.optimalBorrowRateBps - c.minBorrowRateBps) hle)
    generalize ((c.optimalBorrowRateBps - c.minBorrowRateBps) * u + (c.optimalUtilizationBps - 1)) /
      c.optimalUtilizationBps = X at this ⊢
    omega
  · rename_i hlt
    simp only [bind_eq_ok, checkedSub_eq_ok, checkU128_eq_ok] at h
    obtain ⟨range, ⟨-, rfl⟩, above, ⟨-, rfl⟩, ur, ⟨-, rfl⟩, cl, hcl, -, rfl⟩ := h
    obtain ⟨h0, -, -, rfl⟩ := mulDivCeil_eq_ok.mp hcl
    have := ceil_le_of_le_mul h0 (Nat.mul_le_mul_left (c.maxBorrowRateBps - c.optimalBorrowRateBps)
      (show u - c.optimalUtilizationBps ≤ bpsDenominator - c.optimalUtilizationBps by omega))
    generalize ((c.maxBorrowRateBps - c.optimalBorrowRateBps) * (u - c.optimalUtilizationBps) +
      (bpsDenominator - c.optimalUtilizationBps - 1)) / (bpsDenominator - c.optimalUtilizationBps)
      = X at this ⊢
    omega

end Lending
