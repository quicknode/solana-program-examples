import Lending

namespace Lending.Tests

/-- The market owner, who also mints every test token and publishes every price. -/
def owner : Wallet := 0
def supplier : Wallet := 1
def borrower : Wallet := 2
def liquidator : Wallet := 3
def stranger : Wallet := 4
def victim : Wallet := 5
def market : MarketId := 0

/-- `dollars(n)`: a price mantissa at exponent `-18`. -/
def dollars (n : Nat) : Int := n * 10 ^ 18
def cents (n : Nat) : Int := n * 10 ^ 16
/-- `narrow_band`: a tenth of the 1% band `default_config` accepts. -/
def narrowBand (p : Int) : Nat := (p / 1000).toNat

def defaultConfig : ReserveConfig where
  loanToValueBps := 7500
  liquidationThresholdBps := 8000
  liquidationBonusBps := 500
  closeFactorBps := 5000
  reserveFactorBps := 1000
  optimalUtilizationBps := 8000
  minBorrowRateBps := 200
  optimalBorrowRateBps := 2000
  maxBorrowRateBps := 15000
  maxConfidenceBps := 100

/-- A run so far: a state, or the first error. -/
abbrev Run := Except Failure State

def andThen (r : Run) (f : State → Run) : Run :=
  match r with
  | .ok s => f s
  | .error e => .error e

infixl:55 " ⟫ " => andThen

/-- `Env::new`: market 0, owned by `owner`, at slot 0. -/
def start : State where
  ata _ _ := none
  market _ := none
  reserve _ := none
  obligation _ := none
  shareVault _ _ := none
  priceFeed _ _ := none
  slot := 0
  now := 1700000000
  lastRestartSlot := 0
  decimals _ := 6

def env : Run := initializeLendingMarket start owner market

/-- The test's `mint_to` a wallet's token account, creating it if needed. Not a step of a run:
only the tests mint liquidity tokens. -/
def fund (w : Wallet) (t : Token) (amount : Nat) (s : State) : Run :=
  .ok (setAta s w t (some ((s.ata w t).getD 0 + amount)))

/-- Create the account if it is missing, as the tests' helpers do. -/
def ensureAta (w : Wallet) (t : Token) (s : State) : Run :=
  match s.ata w t with
  | some _ => .ok s
  | none => createAta s w t

def setPriceConf (t : Token) (p : Int) (conf : Nat) (s : State) : Run :=
  setPrice s owner market t p (-18) conf

def setPriceOf (t : Token) (p : Int) : State → Run := setPriceConf t p (narrowBand p)

/-- `add_empty_reserve`: reserve `r` for liquidity token `.liq r`. -/
def addEmptyReserve (r : ReserveId) (p : Int) (config : ReserveConfig) (s : State) : Run :=
  .ok s ⟫ setPriceOf (.liq r) p ⟫ (initializeReserve · owner market r (.liq r) config)

def supply (w : Wallet) (r : ReserveId) (amount : Nat) (s : State) : Run :=
  .ok s ⟫ ensureAta w (.share r) ⟫ (refreshReserve · r) ⟫ (depositReserveLiquidity · w r w amount)

def redeem (w : Wallet) (r : ReserveId) (shares : Nat) (s : State) : Run :=
  .ok s ⟫ (refreshReserve · r) ⟫ (redeemReserveCollateral · w r w shares)

/-- `add_reserve`: an empty reserve, then the owner's opening deposit of `MINIMUM_SHARES + 1`. -/
def addReserve (r : ReserveId) (p : Int) (config : ReserveConfig) (s : State) : Run :=
  .ok s ⟫ addEmptyReserve r p config ⟫ fund owner (.liq r) (minimumShares + 1) ⟫
    supply owner r (minimumShares + 1)

def initObligation (w : Wallet) (o : ObligationId) (s : State) : Run :=
  initializeObligation s w market o

def postCollateral (w : Wallet) (o : ObligationId) (r : ReserveId) (shares : Nat) (s : State) : Run :=
  depositObligationCollateral s w o r shares

/-- The price `price_scaled` reads for reserve `r` now. -/
def priceFor (s : State) (r : ReserveId) : Except Failure Nat :=
  match s.reserve r with
  | some res => s.priceOf res
  | none => .error .accountNotInitialized

def refreshAll (rs : List ReserveId) (s : State) : Run :=
  rs.foldl (fun acc r => acc ⟫ (refreshReserve · r)) (.ok s)

def refreshOb (o : ObligationId) (s : State) : Run := refreshObligation s o (priceFor s)

def borrow (w : Wallet) (o : ObligationId) (refresh : List ReserveId) (r : ReserveId)
    (amount : Nat) (s : State) : Run :=
  .ok s ⟫ refreshAll refresh ⟫ refreshOb o ⟫
    (fun s => borrowObligationLiquidity s w o r w amount (priceFor s r))

def repay (w : Wallet) (o : ObligationId) (r : ReserveId) (amount : Nat) (s : State) : Run :=
  .ok s ⟫ (refreshReserve · r) ⟫ (repayObligationLiquidity · w o r amount)

def withdraw (w : Wallet) (o : ObligationId) (refresh : List ReserveId) (r : ReserveId)
    (shares : Nat) (s : State) : Run :=
  .ok s ⟫ refreshAll refresh ⟫ refreshOb o ⟫
    (fun s => withdrawObligationCollateral s w o r w shares (priceFor s r))

def withdrawNoRefresh (w : Wallet) (o : ObligationId) (r : ReserveId) (shares : Nat) (s : State) :
    Run :=
  withdrawObligationCollateral s w o r w shares (priceFor s r)

def liquidate (w : Wallet) (o : ObligationId) (refresh : List ReserveId) (rr cr : ReserveId)
    (amount : Nat) (s : State) : Run :=
  .ok s ⟫ ensureAta w (.share cr) ⟫ refreshAll refresh ⟫ refreshOb o ⟫
    (fun s => liquidateObligation s w o rr cr w amount (priceFor s rr) (priceFor s cr))

def warpSlots (n : Nat) (s : State) : Run := .ok (tick s (s.slot + n) s.now)
def warpSeconds (n : Nat) (s : State) : Run := .ok (tick s (s.slot + 5 * n) (s.now + n))

def failure (r : Run) : Option Failure :=
  match r with
  | .ok _ => none
  | .error e => some e

def bal (r : Run) (w : Wallet) (t : Token) : Option Nat :=
  match r with
  | .ok s => s.ata w t
  | .error _ => none

def res (r : Run) (i : ReserveId) : Option Reserve :=
  match r with
  | .ok s => s.reserve i
  | .error _ => none

def ob (r : Run) (o : ObligationId) : Option Obligation :=
  match r with
  | .ok s => s.obligation o
  | .error _ => none

def vaultBal (r : Run) (o : ObligationId) (i : ReserveId) : Option Nat :=
  match r with
  | .ok s => s.shareVault o i
  | .error _ => none

/-- Apply `f` `n` times. -/
def repeatRun : Nat → (State → Run) → State → Run
  | 0, _, s => .ok s
  | n + 1, f, s => f s ⟫ repeatRun n f

def isSome' {α : Type} (o : Option α) : Bool := o.isSome

/-- `widest_accepted_band(price, max_confidence_bps)` -/
def widestBand (p : Int) (bps : Nat) : Nat := p.toNat * bps / bpsDenominator

def tenthOfAYear : Nat := secondsPerYear / 10

def coll : ReserveId := 0
def brw : ReserveId := 1
def obl : ObligationId := 0

/-- Two reserves at $1, a supplier's 1000 units in the borrow reserve, and a borrower who has
posted 1000 units' worth of collateral shares. -/
def borrowSetup : Run :=
  env ⟫ addReserve coll (dollars 1) defaultConfig ⟫ addReserve brw (dollars 1) defaultConfig ⟫
    fund supplier (.liq brw) 1000000000 ⟫ supply supplier brw 1000000000 ⟫
    fund borrower (.liq coll) 1000000000 ⟫ fund borrower (.liq brw) 0 ⟫
    supply borrower coll 1000000000 ⟫ initObligation borrower obl ⟫
    postCollateral borrower obl coll 1000000000

def both : List ReserveId := [coll, brw]

/-! ## `test_deposit_redeem.rs` -/

def usdc : ReserveId := 0

-- first_deposit_mints_shares_one_to_one_less_the_minimum
def firstDeposit : Run :=
  env ⟫ addEmptyReserve usdc (dollars 1) defaultConfig ⟫ fund supplier (.liq usdc) 1000000000 ⟫
    supply supplier usdc 1000000000
#guard bal firstDeposit supplier (.share usdc) == some (1000000000 - minimumShares)
#guard (res firstDeposit usdc).map (·.availableLiquidity) == some 1000000000
#guard (res firstDeposit usdc).map (·.shareMintSupply) == some (1000000000 - minimumShares)

-- first_deposit_must_exceed_the_minimum
#guard failure (env ⟫ addEmptyReserve usdc (dollars 1) defaultConfig ⟫
  fund supplier (.liq usdc) minimumShares ⟫ supply supplier usdc minimumShares) == some .depositTooSmall

-- raw_token_donation_does_not_inflate_exchange_rate
def donated : Run :=
  env ⟫ addReserve usdc (dollars 1) defaultConfig ⟫ fund supplier (.liq usdc) 1000000000 ⟫
    supply supplier usdc 1000000000 ⟫ fund stranger (.liq usdc) 1000000000 ⟫
    (donateReserve · stranger usdc 1000000000) ⟫ fund victim (.liq usdc) 1000000000 ⟫
    supply victim usdc 1000000000
#guard bal donated victim (.share usdc) == some 1000000000

-- redeem_returns_underlying_liquidity
def redeemed : Run :=
  env ⟫ addReserve usdc (dollars 1) defaultConfig ⟫ fund supplier (.liq usdc) 1000000000 ⟫
    supply supplier usdc 1000000000 ⟫ redeem supplier usdc 1000000000
#guard bal redeemed supplier (.liq usdc) == some 1000000000
#guard bal redeemed supplier (.share usdc) == some 0

-- sole_supplier_leaves_the_minimum_behind
def soleSupplier : Run :=
  firstDeposit ⟫ redeem supplier usdc (1000000000 - minimumShares)
#guard bal soleSupplier supplier (.liq usdc) == some (1000000000 - minimumShares)
#guard (res soleSupplier usdc).map (·.shareMintSupply) == some 0
#guard (res soleSupplier usdc).map (·.availableLiquidity) == some minimumShares
#guard bal (soleSupplier ⟫ fund victim (.liq usdc) 5000 ⟫ supply victim usdc 5000) victim
  (.share usdc) == some 5000

/-! ## `test_rounding.rs` -/

/-- `borrowSetup`, a borrow of `amount`, then a tenth of a year with the borrow reserve
refreshed. -/
def accrued (amount : Nat) : Run :=
  borrowSetup ⟫ borrow borrower obl both brw amount ⟫ warpSeconds tenthOfAYear ⟫
    (refreshReserve · brw)

-- deposit_that_would_mint_zero_shares_is_rejected
#guard (res (accrued 500000000) brw).map (fun r => decide (r.borrowAccumulationFactor > fixedPointScale)) == some true
#guard failure (accrued 500000000 ⟫ fund victim (.liq brw) 1 ⟫ supply victim brw 1) ==
  some .depositTooSmall

-- deposit_redeem_round_trip_creates_no_value: 50 round trips of 777_777_777
def roundTrip (s : State) : Run :=
  match s.ata victim (.share brw) with
  | none => .error .accountNotInitialized
  | some before =>
    .ok s ⟫ supply victim brw 777777777 ⟫ fun s' =>
      redeem victim brw ((s'.ata victim (.share brw)).getD 0 - before) s'
def roundTrips : Run :=
  accrued 500000000 ⟫ fund victim (.liq brw) (2 * 777777777) ⟫ ensureAta victim (.share brw) ⟫
    repeatRun 50 roundTrip
#guard failure roundTrips == none
#guard (bal roundTrips victim (.liq brw)).map (fun b => decide (b ≤ 2 * 777777777)) == some true

-- withdraw_at_health_boundary_then_one_more_unit_fails
def atBoundary : Run :=
  borrowSetup ⟫ borrow borrower obl both brw 600000000 ⟫ withdraw borrower obl both coll 200000000
#guard bal atBoundary borrower (.share coll) == some 200000000
#guard failure (atBoundary ⟫ withdraw borrower obl both coll 1) == some .withdrawTooLarge

/-! ## `test_borrow_repay.rs` -/

-- borrow_up_to_max_ltv_then_one_more_fails
def borrowedMax : Run := borrowSetup ⟫ borrow borrower obl both brw 750000000
#guard bal borrowedMax borrower (.liq brw) == some 750000000
#guard failure (borrowedMax ⟫ borrow borrower obl both brw 1) == some .borrowTooLarge

-- borrow_without_obligation_refresh_is_rejected
#guard failure (borrowSetup ⟫ refreshAll both ⟫
  fun s => borrowObligationLiquidity s borrower obl brw borrower 100000000 (priceFor s brw)) ==
  some .obligationStale

-- borrow_with_stale_price_feed_is_rejected
#guard failure (borrowSetup ⟫ warpSlots 50 ⟫ borrow borrower obl both brw 100000000) ==
  some .stalePriceFeed

-- borrow_against_collateral_priced_with_a_wide_band_is_rejected
def wideBand : Run :=
  borrowSetup ⟫ setPriceConf (.liq coll) (dollars 1) (2 * widestBand (dollars 1) 100)
#guard failure (wideBand ⟫ borrow borrower obl both brw 100000000) ==
  some .oracleConfidenceTooWide
#guard bal (wideBand ⟫ warpSlots 1 ⟫ setPriceOf (.liq coll) (dollars 1) ⟫
  setPriceOf (.liq brw) (dollars 1) ⟫ borrow borrower obl both brw 100000000) borrower
  (.liq brw) == some 100000000

-- confidence_band_at_the_limit_passes_and_one_unit_over_fails
#guard failure (borrowSetup ⟫ setPriceConf (.liq coll) (dollars 1) (widestBand (dollars 1) 100) ⟫
  borrow borrower obl both brw 100000000) == none
#guard failure (borrowSetup ⟫
  setPriceConf (.liq coll) (dollars 1) (widestBand (dollars 1) 100 + 1) ⟫
  borrow borrower obl both brw 100000000) == some .oracleConfidenceTooWide

-- repay_reduces_debt_and_over_repay_clamps
def repaidPart : Run :=
  borrowSetup ⟫ borrow borrower obl both brw 500000000 ⟫ repay borrower obl brw 200000000
#guard (ob repaidPart obl).map (·.borrows.length) == some 1
def repaidAll : Run := repaidPart ⟫ repay borrower obl brw 1000000000
#guard (res repaidAll brw).map (·.borrowedPrincipal) == some 0
#guard (ob repaidAll obl).map (·.borrows.isEmpty) == some true
-- The overpayment is capped at the debt: the borrower paid back exactly the 500 borrowed.
#guard bal repaidAll borrower (.liq brw) == some 0

-- withdraw_blocked_while_borrowed_then_allowed_after_repay
#guard failure (borrowedMax ⟫ withdraw borrower obl both coll 100000000) == some .withdrawTooLarge
#guard bal (borrowedMax ⟫ repay borrower obl brw 750000000 ⟫
  withdraw borrower obl [coll] coll 1000000000) borrower (.share coll) == some 1000000000

-- debt_free_withdraw_needs_no_price_and_no_refresh
def staleNoDebt : Run := borrowSetup ⟫ warpSlots 50
#guard failure (staleNoDebt ⟫ withdraw borrower obl [coll] coll 1000000000) ==
  some .stalePriceFeed
def debtFreeOut : Run := staleNoDebt ⟫ withdrawNoRefresh borrower obl coll 1000000000
#guard bal debtFreeOut borrower (.share coll) == some 1000000000
#guard vaultBal debtFreeOut obl coll == none
#guard (ob debtFreeOut obl).map (fun o => o.deposits.isEmpty && o.borrows.isEmpty && o.stale) ==
  some true

-- withdraw_after_full_repay_needs_no_price
#guard bal (borrowSetup ⟫ borrow borrower obl both brw 500000000 ⟫ repay borrower obl brw 500000000 ⟫
  warpSlots 50 ⟫ withdrawNoRefresh borrower obl coll 1000000000) borrower (.share coll) ==
  some 1000000000

-- withdraw_with_debt_is_refused_while_the_price_is_stale
def staleDebt : Run := borrowSetup ⟫ borrow borrower obl both brw 100000000 ⟫ warpSlots 50
#guard failure (staleDebt ⟫ withdraw borrower obl both coll 1) == some .stalePriceFeed
#guard failure (staleDebt ⟫ withdrawNoRefresh borrower obl coll 1) == some .obligationStale

/-! ## `test_liquidation.rs` -/

def liqSetup : Run :=
  borrowSetup ⟫ borrow borrower obl both brw 700000000 ⟫ fund liquidator (.liq brw) 1000000000

-- healthy_obligation_cannot_be_liquidated
#guard failure (liqSetup ⟫ liquidate liquidator obl both brw coll 100000000) ==
  some .obligationHealthy

-- unhealthy_obligation_liquidated_with_bonus_capped_by_close_factor
def liq80 : Run :=
  liqSetup ⟫ setPriceOf (.liq coll) (cents 80) ⟫ liquidate liquidator obl both brw coll 1000000000
#guard bal liq80 liquidator (.liq brw) == some (1000000000 - 350000000)
#guard (res liq80 brw).map (·.availableLiquidity) ==
  (res liqSetup brw).map (·.availableLiquidity + 350000000)
#guard bal liq80 liquidator (.share coll) == some 459375000
#guard (ob liq80 obl).map (lookup ·.deposits coll) == some (some (1000000000 - 459375000))

-- over_seizing_liquidation_rejected_smaller_succeeds
def crashed : Run := liqSetup ⟫ setPriceOf (.liq coll) (cents 10)
#guard failure (crashed ⟫ liquidate liquidator obl both brw coll 350000000) ==
  some .liquidationTooLarge
#guard bal (crashed ⟫ liquidate liquidator obl both brw coll 50000000) liquidator (.share coll) ==
  some 525000000

-- seizing_all_collateral_closes_the_vault_into_the_obligation
def seizeAllPrice : Int := 367500000000000000
def seizedAll : Run :=
  liqSetup ⟫ setPriceOf (.liq coll) seizeAllPrice ⟫ liquidate liquidator obl both brw coll 350000000
#guard bal seizedAll liquidator (.share coll) == some 1000000000
#guard (ob seizedAll obl).map (·.deposits.isEmpty) == some true
#guard vaultBal seizedAll obl coll == none

-- seizing_all_collateral_sweeps_donated_shares_to_the_liquidator
def sweptDonation : Run :=
  liqSetup ⟫ fund stranger (.liq coll) 5000000 ⟫ supply stranger coll 5000000 ⟫
    (donateShareVault · stranger obl coll 5000000)
#guard vaultBal sweptDonation obl coll == some 1005000000
#guard bal (sweptDonation ⟫ setPriceOf (.liq coll) seizeAllPrice ⟫
  liquidate liquidator obl both brw coll 350000000) liquidator (.share coll) == some 1005000000

-- partial_liquidation_keeps_the_vault_open
#guard vaultBal liq80 obl coll == some (1000000000 - 459375000)

-- close_obligation_refused_while_debt_remains_after_full_liquidation
#guard failure (seizedAll ⟫ (closeObligation · borrower obl)) == some .obligationNotEmpty

-- owner_can_liquidate_their_own_obligation
#guard failure (liqSetup ⟫ setPriceOf (.liq coll) (cents 80) ⟫ fund borrower (.liq brw) 100000000 ⟫
  liquidate borrower obl both brw coll 100000000) == none

/-! ## `test_close_obligation.rs` -/

-- close_obligation_returns_rent_to_owner
#guard (ob (borrowSetup ⟫ withdrawNoRefresh borrower obl coll 1000000000 ⟫
  (closeObligation · borrower obl)) obl).isNone

-- close_obligation_with_collateral_is_refused
#guard failure (borrowSetup ⟫ (closeObligation · borrower obl)) == some .obligationNotEmpty
#guard vaultBal borrowSetup obl coll == some 1000000000

-- close_obligation_with_debt_is_refused
#guard failure (borrowSetup ⟫ borrow borrower obl both brw 100000000 ⟫
  (closeObligation · borrower obl)) == some .obligationNotEmpty

-- non_owner_cannot_close_obligation
#guard failure (borrowSetup ⟫ withdrawNoRefresh borrower obl coll 1000000000 ⟫
  (closeObligation · stranger obl)) == some .constraintAddress

-- partial_withdraw_keeps_the_vault_open
def partialOut : Run := borrowSetup ⟫ withdrawNoRefresh borrower obl coll 400000000
#guard vaultBal partialOut obl coll == some 600000000
#guard (ob partialOut obl).map (lookup ·.deposits coll) == some (some 600000000)

-- redeposit_after_full_withdraw_recreates_the_vault
#guard vaultBal (borrowSetup ⟫ withdrawNoRefresh borrower obl coll 1000000000 ⟫
  postCollateral borrower obl coll 1000000000) obl coll == some 1000000000

-- donated_shares_cannot_keep_the_vault_open
#guard vaultBal (borrowSetup ⟫ fund stranger (.liq coll) 5000000 ⟫ supply stranger coll 5000000 ⟫
  (donateShareVault · stranger obl coll 5000000) ⟫
  withdrawNoRefresh borrower obl coll 1000000000) obl coll == none

/-! ## `test_reserve.rs` -/

-- init_market_and_reserve
def emptyReserve : Run := env ⟫ addEmptyReserve usdc (dollars 1) defaultConfig
#guard (res emptyReserve usdc).map (fun r => (r.lendingMarket, r.liquidityMint,
  r.liquidityDecimals, r.availableLiquidity, r.shareMintSupply, r.borrowedPrincipal,
  r.borrowAccumulationFactor)) == some (market, .liq usdc, 6, 0, 0, 0, fixedPointScale)

def usdcReserve : Run := env ⟫ addReserve usdc (dollars 1) defaultConfig
def update (c : ReserveConfig) (s : State) : Run := updateReserveConfig s owner usdc c

-- rejects_ltv_above_liquidation_threshold
#guard failure (usdcReserve ⟫ update { defaultConfig with
  loanToValueBps := 9000, liquidationThresholdBps := 8000 }) == some .invalidConfig
-- rejects_misordered_interest_rate_curve
#guard failure (usdcReserve ⟫ update { defaultConfig with
  minBorrowRateBps := 5000, optimalBorrowRateBps := 2000, maxBorrowRateBps := 15000 }) ==
  some .invalidConfig
-- rejects_confidence_limit_wider_than_the_price
#guard failure (usdcReserve ⟫ update { defaultConfig with maxConfidenceBps := 10001 }) ==
  some .invalidConfig
#guard (res (usdcReserve ⟫ update { defaultConfig with maxConfidenceBps := 10000 }) usdc).map
  (·.config.maxConfidenceBps) == some 10000
-- rejects_zero_confidence_limit
#guard failure (usdcReserve ⟫ update { defaultConfig with maxConfidenceBps := 0 }) ==
  some .invalidConfig
-- accepts_valid_config_update
#guard (res (usdcReserve ⟫ update { defaultConfig with loanToValueBps := 7800 }) usdc).map
  (·.config.loanToValueBps) == some 7800
-- rejects_borrow_rate_above_ceiling_on_update
#guard failure (usdcReserve ⟫ update { defaultConfig with maxBorrowRateBps := 30001 }) ==
  some .borrowRateAboveCeiling
-- accepts_borrow_rate_at_ceiling
#guard failure (usdcReserve ⟫ update { defaultConfig with maxBorrowRateBps := 30000 }) == none
-- rejects_lowering_liquidation_threshold
#guard failure (usdcReserve ⟫ update { defaultConfig with liquidationThresholdBps := 7900 }) ==
  some .riskLimitLowered
-- accepts_lowering_loan_to_value
#guard failure (usdcReserve ⟫ update { defaultConfig with loanToValueBps := 0 }) == none
-- rejects_unpayable_liquidation_bonus_on_update
#guard failure (usdcReserve ⟫ update { defaultConfig with
  liquidationThresholdBps := 9600, liquidationBonusBps := 500 }) == some .liquidationBonusUnpayable

-- a_timestamp_behind_the_last_accrual_charges_nothing
#guard (res (borrowSetup ⟫ borrow borrower obl both brw 500000000 ⟫
  (fun s => .ok (tick s (s.slot + 5) (s.now - 100))) ⟫ (refreshReserve · brw)) brw).map
  (·.borrowAccumulationFactor) == some fixedPointScale

/-! ## `test_interest.rs` -/

-- interest_accrues_on_borrows_over_time
def interest : Run := accrued 500000000
#guard (res interest brw).map (fun r => decide (r.borrowAccumulationFactor > fixedPointScale)) == some true
#guard (bal (interest ⟫ redeem supplier brw 100000000) supplier (.liq brw)).map
  (fun b => decide (b > 100000000)) == some true

-- program_fees_accrue_and_owner_can_collect
#guard (res (borrowSetup ⟫ borrow borrower obl both brw 500000000) brw).map
  (·.accumulatedProgramFees) == some 0
#guard (res interest brw).map (fun r =>
  r.accumulatedProgramFees ==
    (debtOf r.borrowedPrincipal r.borrowAccumulationFactor - 500000000 + 9) / 10) == some true
#guard (res interest brw).map (fun r => decide (r.accumulatedProgramFees > 0)) == some true
def collected : Run := interest ⟫ (collectProgramFees · owner brw owner)
#guard bal collected owner (.liq brw) == (res interest brw).map (·.accumulatedProgramFees)
#guard (res collected brw).map (·.accumulatedProgramFees) == some 0

/-! ## `test_security.rs` -/

-- cross_market_reserve_is_rejected
def foreign : ReserveId := 5
def crossMarket : Run :=
  usdcReserve ⟫ (initializeLendingMarket · stranger 1) ⟫
    (setPrice · stranger 1 (.liq foreign) (dollars 1) (-18) (narrowBand (dollars 1))) ⟫
    (initializeReserve · stranger 1 foreign (.liq foreign) defaultConfig) ⟫
    fund borrower (.liq usdc) 1000000000 ⟫ supply borrower usdc 1000000000 ⟫
    initObligation borrower obl ⟫ fund borrower (.share foreign) 0
#guard failure crossMarket == none
#guard failure (crossMarket ⟫ postCollateral borrower obl foreign 1) == some .marketMismatch

-- non_owner_cannot_write_market_price_feed
#guard failure (usdcReserve ⟫
  (setPrice · stranger market (.liq usdc) (dollars 1000000) (-18) 0)) == some .constraintAddress

end Lending.Tests
