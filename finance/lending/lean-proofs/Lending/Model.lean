/-!
# A model of the lending program

A hand-written Lean model of the Anchor v2 program in `../anchor/programs/lending/src/`. Each
handler follows the Rust statement by statement: first the checks the account constraints make,
in the order of the fields in the `#[derive(Accounts)]` struct, then the handler body, with the
same rounding (`mul_div_floor`, `mul_div_ceil`) and the same overflow checks on `u64` and `u128`.

Token accounts are modelled by their balances. A wallet's token account for a token is
`State.ata wallet token`: `none` if it does not exist, `some balance` if it does. The program
accepts any token account for the user side of a transfer; the model uses one per wallet and
token.

A token is either a liquidity token (`Token.liq`) or the share token of a reserve
(`Token.share r`, the mint at the PDA `["share_mint", reserve]`). A reserve's liquidity vault (the
PDA `["liquidity_vault", reserve]`) exists exactly while the reserve does, and reserves are never
closed, so its balance is stored in the reserve as `Reserve.vault`. The collateral vault of an
obligation for a reserve (the PDA `["obligation_share_vault", reserve, obligation]`) is
`State.shareVault obligation reserve`.

Prices are the outcome of `PriceFeed::price_scaled`: the handlers that read a price take that
outcome as an argument (`Except Failure Nat`), so a run may use any outcome of the oracle checks.
`State.priceOf` computes it from a price feed exactly as the Rust does, for the tests.
-/

namespace Lending

/-- Every `u64` value is below `2 ^ 64`. -/
def u64Limit : Nat := 2 ^ 64

/-- Every `u128` value is below `2 ^ 128`. -/
def u128Limit : Nat := 2 ^ 128

/-- `FIXED_POINT_SCALE` -/
def fixedPointScale : Nat := 10 ^ 18

/-- `BPS_DENOMINATOR` -/
def bpsDenominator : Nat := 10000

/-- `BORROW_RATE_CEILING_BPS` -/
def borrowRateCeilingBps : Nat := 30000

/-- `MAX_OBLIGATION_RESERVES` -/
def maxObligationReserves : Nat := 4

/-- `SECONDS_PER_YEAR` -/
def secondsPerYear : Nat := 31536000

/-- `MAX_PRICE_STALENESS_SLOTS` -/
def maxPriceStalenessSlots : Nat := 25

/-- `MINIMUM_SHARES` -/
def minimumShares : Nat := 1000

/-- Why an instruction fails. -/
inductive Failure
  /-- `LendingError::MathOverflow` -/
  | mathOverflow
  /-- `LendingError::InvalidConfig` -/
  | invalidConfig
  /-- `LendingError::ZeroAmount` -/
  | zeroAmount
  /-- `LendingError::DepositTooSmall` -/
  | depositTooSmall
  /-- `LendingError::InsufficientReserveLiquidity` -/
  | insufficientReserveLiquidity
  /-- `LendingError::ReserveStale` -/
  | reserveStale
  /-- `LendingError::ObligationStale` -/
  | obligationStale
  /-- `LendingError::StalePriceFeed` -/
  | stalePriceFeed
  /-- `LendingError::PricePredatesRestart` -/
  | pricePredatesRestart
  /-- `LendingError::InvalidOraclePrice` -/
  | invalidOraclePrice
  /-- `LendingError::OracleConfidenceTooWide` -/
  | oracleConfidenceTooWide
  /-- `LendingError::BorrowTooLarge` -/
  | borrowTooLarge
  /-- `LendingError::WithdrawTooLarge` -/
  | withdrawTooLarge
  /-- `LendingError::ObligationHealthy` -/
  | obligationHealthy
  /-- `LendingError::TooManyReserves` -/
  | tooManyReserves
  /-- `LendingError::ReserveNotFound` -/
  | reserveNotFound
  /-- `LendingError::InvalidObligationAccount` -/
  | invalidObligationAccount
  /-- `LendingError::MarketMismatch` -/
  | marketMismatch
  /-- `LendingError::LiquidationTooLarge` -/
  | liquidationTooLarge
  /-- `LendingError::NothingToCollect` -/
  | nothingToCollect
  /-- `LendingError::ObligationNotEmpty` -/
  | obligationNotEmpty
  /-- `LendingError::BorrowRateAboveCeiling` -/
  | borrowRateAboveCeiling
  /-- `LendingError::RiskLimitLowered` -/
  | riskLimitLowered
  /-- `LendingError::LiquidationBonusUnpayable` -/
  | liquidationBonusUnpayable
  /-- An `address = ...` constraint does not hold: the signer is not the account's owner. -/
  | constraintAddress
  /-- An account the instruction requires does not exist. -/
  | accountNotInitialized
  /-- `init` of an account that already exists. -/
  | accountAlreadyInUse
  /-- The token program refuses a transfer or burn larger than the source's balance. -/
  | insufficientFunds
  /-- The token program refuses a transfer or mint that would take an account past
  `u64::MAX`. -/
  | overflow
  /-- One account loaded into two writable slots of a token transfer. -/
  | accountBorrowFailed
  deriving DecidableEq, Repr

abbrev Wallet := Nat
abbrev MarketId := Nat
abbrev ReserveId := Nat
abbrev ObligationId := Nat

/-- A mint: a liquidity token, or the share token of a reserve. -/
inductive Token
  | liq (m : Nat)
  | share (r : ReserveId)
  deriving DecidableEq, Repr

/-- `ReserveConfig`. Every field is a `u16` in basis points. -/
structure ReserveConfig where
  loanToValueBps : Nat
  liquidationThresholdBps : Nat
  liquidationBonusBps : Nat
  closeFactorBps : Nat
  reserveFactorBps : Nat
  optimalUtilizationBps : Nat
  minBorrowRateBps : Nat
  optimalBorrowRateBps : Nat
  maxBorrowRateBps : Nat
  maxConfidenceBps : Nat
  deriving DecidableEq, Repr

/-- A reserve account, with its liquidity vault's balance. -/
structure Reserve where
  /-- `Reserve.lending_market` -/
  lendingMarket : MarketId
  /-- `Reserve.liquidity_mint` -/
  liquidityMint : Token
  /-- `Reserve.liquidity_decimals` -/
  liquidityDecimals : Nat
  /-- `Reserve.available_liquidity` -/
  availableLiquidity : Nat
  /-- `Reserve.share_mint_supply` -/
  shareMintSupply : Nat
  /-- `Reserve.borrowed_principal` -/
  borrowedPrincipal : Nat
  /-- `Reserve.borrow_accumulation_factor` -/
  borrowAccumulationFactor : Nat
  /-- `Reserve.last_update_slot` -/
  lastUpdateSlot : Nat
  /-- `Reserve.last_accrual_timestamp` -/
  lastAccrualTimestamp : Nat
  /-- `Reserve.accumulated_program_fees` -/
  accumulatedProgramFees : Nat
  /-- `Reserve.config` -/
  config : ReserveConfig
  /-- The balance of the reserve's liquidity vault. -/
  vault : Nat
  deriving DecidableEq, Repr

/-- An obligation account. Each entry of `deposits` is `(reserve, deposited_shares)` and each
entry of `borrows` is `(reserve, borrowed_principal)`, in the order the Rust stores them. The
entries' cached `market_value` is written by `refresh_obligation` and read by no handler, so it
is not modelled. -/
structure Obligation where
  lendingMarket : MarketId
  owner : Wallet
  lastUpdateSlot : Nat
  stale : Bool
  depositedValue : Nat
  borrowedValue : Nat
  allowedBorrowValue : Nat
  unhealthyBorrowValue : Nat
  deposits : List (ReserveId × Nat)
  borrows : List (ReserveId × Nat)
  deriving DecidableEq, Repr

/-- A `PriceFeed` account. -/
structure PriceFeed where
  priceMantissa : Int
  exponent : Int
  confidence : Nat
  lastUpdatedSlot : Nat
  deriving DecidableEq, Repr

/-- A `LendingMarket` account: only its owner matters to the handlers. -/
structure LendingMarket where
  owner : Wallet
  deriving DecidableEq, Repr

structure State where
  ata : Wallet → Token → Option Nat
  market : MarketId → Option LendingMarket
  reserve : ReserveId → Option Reserve
  obligation : ObligationId → Option Obligation
  /-- The collateral vault of each obligation for each reserve. -/
  shareVault : ObligationId → ReserveId → Option Nat
  /-- The price feed at the PDA `["price_feed", market, mint]`. -/
  priceFeed : MarketId → Token → Option PriceFeed
  /-- The clock's `slot`. -/
  slot : Nat
  /-- The clock's `unix_timestamp`. -/
  now : Nat
  /-- The `LastRestartSlot` sysvar. -/
  lastRestartSlot : Nat
  /-- Each mint's `decimals`. -/
  decimals : Token → Nat

/-! ## Checked arithmetic -/

/-- `require!(c, e)` -/
def require (c : Prop) [Decidable c] (e : Failure) : Except Failure Unit :=
  if c then .ok () else .error e

/-- An account that must exist. -/
def getSome {α : Type} (o : Option α) (e : Failure) : Except Failure α :=
  match o with
  | some a => .ok a
  | none => .error e

/-- `u64::try_from`, or a `checked_add` on `u64`. -/
def checkU64 (x : Nat) : Except Failure Nat :=
  if x < u64Limit then .ok x else .error .mathOverflow

/-- A `checked_mul` or `checked_add` on `u128`. -/
def checkU128 (x : Nat) : Except Failure Nat :=
  if x < u128Limit then .ok x else .error .mathOverflow

/-- `checked_sub` -/
def checkedSub (a b : Nat) : Except Failure Nat :=
  if b ≤ a then .ok (a - b) else .error .mathOverflow

/-- `ten_pow`: `10 ^ e` as a `u128`. -/
def tenPow (e : Nat) : Except Failure Nat := checkU128 (10 ^ e)

/-- `mul_div_floor` -/
def mulDivFloor (a b d : Nat) : Except Failure Nat := do
  require (0 < d) .mathOverflow
  let p ← checkU128 (a * b)
  pure (p / d)

/-- `mul_div_ceil` -/
def mulDivCeil (a b d : Nat) : Except Failure Nat := do
  require (0 < d) .mathOverflow
  let p ← checkU128 (a * b)
  let q ← checkU128 (p + (d - 1))
  pure (q / d)

/-- `Rounding` -/
inductive Rounding
  | down
  | up
  deriving DecidableEq, Repr

def mulDiv (a b d : Nat) : Rounding → Except Failure Nat
  | .down => mulDivFloor a b d
  | .up => mulDivCeil a b d

/-- `market_value` -/
def marketValue (amount decimals price : Nat) (rounding : Rounding) : Except Failure Nat := do
  let divisor ← tenPow decimals
  mulDiv amount price divisor rounding

/-- `value_to_amount` -/
def valueToAmount (value decimals price : Nat) (rounding : Rounding) : Except Failure Nat := do
  let multiplier ← tenPow decimals
  let amount ← mulDiv value multiplier price rounding
  checkU64 amount

/-- `price_mantissa_to_scaled`. The model does not bound the exponent to an `i32`. -/
def priceMantissaToScaled (mantissa : Nat) (exponent : Int) : Except Failure Nat :=
  let net := exponent + 18
  if 0 ≤ net then do
    let p ← tenPow net.toNat
    checkU128 (mantissa * p)
  else do
    let p ← tenPow (-net).toNat
    pure (mantissa / p)

/-- `PriceFeed::price_scaled(current_slot, max_confidence_bps)`, with the `LastRestartSlot`
sysvar `lastRestart`. -/
def PriceFeed.priceScaled (f : PriceFeed) (slot lastRestart maxConfidenceBps : Nat) :
    Except Failure Nat := do
  let age ← checkedSub slot f.lastUpdatedSlot
  require (age ≤ maxPriceStalenessSlots) .stalePriceFeed
  require (lastRestart = 0 ∨ lastRestart < f.lastUpdatedSlot) .pricePredatesRestart
  require (0 < f.priceMantissa) .invalidOraclePrice
  let band := f.confidence * bpsDenominator
  let limit ← checkU128 (f.priceMantissa.toNat * maxConfidenceBps)
  require (band ≤ limit) .oracleConfidenceTooWide
  priceMantissaToScaled f.priceMantissa.toNat f.exponent

/-! ## Reserves -/

/-- `ReserveConfig::validate` -/
def ReserveConfig.validate (c : ReserveConfig) : Except Failure Unit := do
  require (c.loanToValueBps ≤ bpsDenominator ∧ c.liquidationThresholdBps ≤ bpsDenominator ∧
    c.liquidationBonusBps ≤ bpsDenominator ∧ c.closeFactorBps ≤ bpsDenominator ∧
    c.reserveFactorBps ≤ bpsDenominator ∧ c.optimalUtilizationBps ≤ bpsDenominator ∧
    c.maxConfidenceBps ≤ bpsDenominator) .invalidConfig
  require (0 < c.closeFactorBps) .invalidConfig
  require (0 < c.maxConfidenceBps) .invalidConfig
  require (0 < c.optimalUtilizationBps ∧ c.optimalUtilizationBps < bpsDenominator) .invalidConfig
  require (c.loanToValueBps ≤ c.liquidationThresholdBps) .invalidConfig
  require (c.liquidationThresholdBps * (bpsDenominator + c.liquidationBonusBps) ≤
    bpsDenominator * bpsDenominator) .liquidationBonusUnpayable
  require (c.minBorrowRateBps ≤ borrowRateCeilingBps ∧ c.optimalBorrowRateBps ≤ borrowRateCeilingBps ∧
    c.maxBorrowRateBps ≤ borrowRateCeilingBps) .borrowRateAboveCeiling
  require (c.minBorrowRateBps ≤ c.optimalBorrowRateBps ∧
    c.optimalBorrowRateBps ≤ c.maxBorrowRateBps) .invalidConfig

/-- What `ReserveConfig::validate` accepts. -/
def ReserveConfig.Valid (c : ReserveConfig) : Prop :=
  (c.loanToValueBps ≤ bpsDenominator ∧ c.liquidationThresholdBps ≤ bpsDenominator ∧
    c.liquidationBonusBps ≤ bpsDenominator ∧ c.closeFactorBps ≤ bpsDenominator ∧
    c.reserveFactorBps ≤ bpsDenominator ∧ c.optimalUtilizationBps ≤ bpsDenominator ∧
    c.maxConfidenceBps ≤ bpsDenominator) ∧
  0 < c.closeFactorBps ∧ 0 < c.maxConfidenceBps ∧
  (0 < c.optimalUtilizationBps ∧ c.optimalUtilizationBps < bpsDenominator) ∧
  c.loanToValueBps ≤ c.liquidationThresholdBps ∧
  c.liquidationThresholdBps * (bpsDenominator + c.liquidationBonusBps) ≤
    bpsDenominator * bpsDenominator ∧
  (c.minBorrowRateBps ≤ borrowRateCeilingBps ∧ c.optimalBorrowRateBps ≤ borrowRateCeilingBps ∧
    c.maxBorrowRateBps ≤ borrowRateCeilingBps) ∧
  (c.minBorrowRateBps ≤ c.optimalBorrowRateBps ∧ c.optimalBorrowRateBps ≤ c.maxBorrowRateBps)

/-- `Reserve::current_borrowed_amount` -/
def Reserve.currentBorrowedAmount (r : Reserve) : Except Failure Nat := do
  let a ← mulDivCeil r.borrowedPrincipal r.borrowAccumulationFactor fixedPointScale
  checkU64 a

/-- `Reserve::gross_liquidity`. A `u64` plus a `u64` never overflows the `u128` sum. -/
def Reserve.grossLiquidity (r : Reserve) : Except Failure Nat := do
  let c ← r.currentBorrowedAmount
  pure (r.availableLiquidity + c)

/-- `Reserve::total_liquidity` -/
def Reserve.totalLiquidity (r : Reserve) : Except Failure Nat := do
  let g ← r.grossLiquidity
  checkedSub g r.accumulatedProgramFees

/-- `Reserve::total_shares`. A `u64` plus `MINIMUM_SHARES` never overflows the `u128` sum. -/
def Reserve.totalShares (r : Reserve) : Nat := r.shareMintSupply + minimumShares

/-- `Reserve::utilization_bps` -/
def Reserve.utilizationBps (r : Reserve) : Except Failure Nat := do
  let gross ← r.grossLiquidity
  if gross = 0 then pure 0 else do
  let c ← r.currentBorrowedAmount
  mulDivCeil c bpsDenominator gross

/-- The annual rate, in basis points, on the kinked curve at utilization `u`. -/
def ReserveConfig.aprBps (c : ReserveConfig) (u : Nat) : Except Failure Nat :=
  if u ≤ c.optimalUtilizationBps then do
    let range ← checkedSub c.optimalBorrowRateBps c.minBorrowRateBps
    let climbed ← mulDivCeil range u c.optimalUtilizationBps
    checkU128 (c.minBorrowRateBps + climbed)
  else do
    let range ← checkedSub c.maxBorrowRateBps c.optimalBorrowRateBps
    let above ← checkedSub u c.optimalUtilizationBps
    let utilizationRange ← checkedSub bpsDenominator c.optimalUtilizationBps
    let climbed ← mulDivCeil range above utilizationRange
    checkU128 (c.optimalBorrowRateBps + climbed)

/-- `Reserve::current_borrow_rate_per_second` -/
def Reserve.currentBorrowRatePerSecond (r : Reserve) : Except Failure Nat := do
  let u ← r.utilizationBps
  let apr ← r.config.aprBps u
  let perYear ← checkU128 (bpsDenominator * secondsPerYear)
  mulDivCeil apr fixedPointScale perYear

/-- The interest part of `accrue_interest`, run when time has passed and something is
borrowed: the new accumulation factor and the program's fee. -/
def Reserve.accrueStep (r : Reserve) (elapsed : Nat) : Except Failure Reserve := do
  let before ← r.currentBorrowedAmount
  let rate ← r.currentBorrowRatePerSecond
  let accrued ← checkU128 (rate * elapsed)
  let growth ← checkU128 (fixedPointScale + accrued)
  let factor ← mulDivCeil r.borrowAccumulationFactor growth fixedPointScale
  let r1 := { r with borrowAccumulationFactor := factor }
  let after ← r1.currentBorrowedAmount
  let interest := after - before
  let fee ← mulDivCeil interest r.config.reserveFactorBps bpsDenominator
  let fee ← checkU64 fee
  let fees ← checkU64 (r.accumulatedProgramFees + fee)
  pure { r1 with accumulatedProgramFees := fees }

/-- The accrual part of `Reserve::accrue_interest`: when time has passed
(`current_timestamp > last_accrual_timestamp`), run `accrueStep` if something is borrowed, then
record the timestamp; otherwise change nothing. Timestamps are `Nat`s, so the `i64` subtraction
cannot overflow. -/
def Reserve.accrueIfDue (r : Reserve) (now : Nat) : Except Failure Reserve :=
  if r.lastAccrualTimestamp < now then
    if 0 < r.borrowedPrincipal then do
      let r' ← r.accrueStep (now - r.lastAccrualTimestamp)
      pure { r' with lastAccrualTimestamp := now }
    else pure { r with lastAccrualTimestamp := now }
  else pure r

/-- `Reserve::accrue_interest(current_slot, current_timestamp)` -/
def Reserve.accrueInterest (r : Reserve) (slot now : Nat) : Except Failure Reserve := do
  let r ← r.accrueIfDue now
  pure { r with lastUpdateSlot := slot }

/-! ## Obligation entries -/

/-- The value of the entry for reserve `r`: the first one, as `iter().position` finds. -/
def lookup : List (ReserveId × Nat) → ReserveId → Option Nat
  | [], _ => none
  | (k, v) :: t, r => if k = r then some v else lookup t r

/-- Write `x` into the entry for `r`. -/
def setEntry : List (ReserveId × Nat) → ReserveId → Nat → List (ReserveId × Nat)
  | [], _, _ => []
  | (k, v) :: t, r, x => if k = r then (k, x) :: t else (k, v) :: setEntry t r x

/-- `Vec::remove` of the entry for `r`. -/
def eraseEntry : List (ReserveId × Nat) → ReserveId → List (ReserveId × Nat)
  | [], _ => []
  | (k, v) :: t, r => if k = r then t else (k, v) :: eraseEntry t r

/-- `upsert_collateral` and `upsert_borrow`: append an empty entry for `r` if there is none and
the list has room. -/
def upsert (l : List (ReserveId × Nat)) (r : ReserveId) : Except Failure (List (ReserveId × Nat)) :=
  match lookup l r with
  | some _ => .ok l
  | none => if l.length < maxObligationReserves then .ok (l ++ [(r, 0)]) else .error .tooManyReserves

/-- Write `x` into the entry for `r`, and remove the entry if `x = 0`, as withdrawals,
repayments and liquidations do. -/
def updateEntry (l : List (ReserveId × Nat)) (r : ReserveId) (x : Nat) : List (ReserveId × Nat) :=
  if x = 0 then eraseEntry l r else setEntry l r x

/-! ## Updates -/

def setAta (s : State) (w : Wallet) (t : Token) (v : Option Nat) : State :=
  { s with ata := fun w' t' => if w' = w ∧ t' = t then v else s.ata w' t' }

def setMarket (s : State) (m : MarketId) (v : Option LendingMarket) : State :=
  { s with market := fun m' => if m' = m then v else s.market m' }

def setReserve (s : State) (r : ReserveId) (v : Option Reserve) : State :=
  { s with reserve := fun r' => if r' = r then v else s.reserve r' }

def setObligation (s : State) (o : ObligationId) (v : Option Obligation) : State :=
  { s with obligation := fun o' => if o' = o then v else s.obligation o' }

def setShareVault (s : State) (o : ObligationId) (r : ReserveId) (v : Option Nat) : State :=
  { s with shareVault := fun o' r' => if o' = o ∧ r' = r then v else s.shareVault o' r' }

def setPriceFeed (s : State) (m : MarketId) (t : Token) (v : Option PriceFeed) : State :=
  { s with priceFeed := fun m' t' => if m' = m ∧ t' = t then v else s.priceFeed m' t' }

/-- The token program's side of a transfer out of, or a burn from, a token account. -/
def debit (s : State) (w : Wallet) (t : Token) (amount : Nat) : Except Failure State :=
  match s.ata w t with
  | none => .error .accountNotInitialized
  | some b => if amount ≤ b then .ok (setAta s w t (some (b - amount))) else .error .insufficientFunds

/-- The token program's side of a transfer into, or a mint to, a token account. -/
def credit (s : State) (w : Wallet) (t : Token) (amount : Nat) : Except Failure State :=
  match s.ata w t with
  | none => .error .accountNotInitialized
  | some b => if b + amount < u64Limit then .ok (setAta s w t (some (b + amount))) else .error .overflow

/-- A mint account exists: every liquidity token's does, and a reserve's share mint exists with
the reserve. -/
def mintExists (s : State) : Token → Prop
  | .liq _ => True
  | .share r => (s.reserve r).isSome

instance (s : State) (t : Token) : Decidable (mintExists s t) := by
  cases t <;> unfold mintExists <;> infer_instance

/-- The price feed of reserve `res`, at `["price_feed", market, mint]`, read at the current slot:
`PriceFeed::price_scaled`. -/
def State.priceOf (s : State) (res : Reserve) : Except Failure Nat := do
  let f ← getSome (s.priceFeed res.lendingMarket res.liquidityMint) .accountNotInitialized
  f.priceScaled s.slot s.lastRestartSlot res.config.maxConfidenceBps

/-! ## The program's handlers: administration -/

/-- `initialize_lending_market(market_id)`, signed by `signer`. -/
def initializeLendingMarket (s : State) (signer : Wallet) (m : MarketId) : Except Failure State := do
  -- `lending_market`: `init`.
  require (s.market m = none) .accountAlreadyInUse
  pure (setMarket s m (some { owner := signer }))

/-- `initialize_reserve(config)`, signed by `signer`, creating the reserve `r` of market `m` for
the mint `mint`. -/
def initializeReserve (s : State) (signer : Wallet) (m : MarketId) (r : ReserveId) (mint : Token)
    (config : ReserveConfig) : Except Failure State := do
  -- `lending_market`: must exist; `owner`: `address = lending_market.owner`.
  let market ← getSome (s.market m) .accountNotInitialized
  require (signer = market.owner) .constraintAddress
  -- `reserve`: `init`.
  require (s.reserve r = none) .accountAlreadyInUse
  -- `liquidity_mint`: must exist. The vault and share mint are new PDAs.
  require (mintExists s mint) .accountNotInitialized
  -- `price_feed`: must exist.
  let _ ← getSome (s.priceFeed m mint) .accountNotInitialized
  -- `handle_initialize_reserve`
  config.validate
  pure (setReserve s r (some
    { lendingMarket := m, liquidityMint := mint, liquidityDecimals := s.decimals mint,
      availableLiquidity := 0, shareMintSupply := 0, borrowedPrincipal := 0,
      borrowAccumulationFactor := fixedPointScale, lastUpdateSlot := s.slot,
      lastAccrualTimestamp := s.now, accumulatedProgramFees := 0, config, vault := 0 }))

/-- `update_reserve_config(config)`, signed by `signer`, on reserve `r`. -/
def updateReserveConfig (s : State) (signer : Wallet) (r : ReserveId) (config : ReserveConfig) :
    Except Failure State := do
  let res ← getSome (s.reserve r) .accountNotInitialized
  -- `lending_market`: `address = reserve.lending_market`; `owner`: its owner.
  let market ← getSome (s.market res.lendingMarket) .accountNotInitialized
  require (signer = market.owner) .constraintAddress
  -- `handle_update_reserve_config`
  config.validate
  require (res.config.liquidationThresholdBps ≤ config.liquidationThresholdBps) .riskLimitLowered
  let res ← res.accrueInterest s.slot s.now
  pure (setReserve s r (some { res with config }))

/-- `set_price(price_mantissa, exponent, confidence)`, signed by `signer`, for market `m` and
mint `mint`. -/
def setPrice (s : State) (signer : Wallet) (m : MarketId) (mint : Token) (mantissa exponent : Int)
    (confidence : Nat) : Except Failure State := do
  let market ← getSome (s.market m) .accountNotInitialized
  require (signer = market.owner) .constraintAddress
  -- `price_feed`: `init_if_needed`; `mint`: must exist.
  require (mintExists s mint) .accountNotInitialized
  pure (setPriceFeed s m mint (some
    { priceMantissa := mantissa, exponent, confidence, lastUpdatedSlot := s.slot }))

/-- `collect_program_fees()`, signed by `signer`, on reserve `r`, paying into `dst`'s account. -/
def collectProgramFees (s : State) (signer : Wallet) (r : ReserveId) (dst : Wallet) :
    Except Failure State := do
  let res ← getSome (s.reserve r) .accountNotInitialized
  let market ← getSome (s.market res.lendingMarket) .accountNotInitialized
  require (signer = market.owner) .constraintAddress
  -- `handle_collect_program_fees`
  require (res.lastUpdateSlot = s.slot) .reserveStale
  let amount := min res.accumulatedProgramFees res.availableLiquidity
  require (0 < amount) .nothingToCollect
  -- The transfer from the vault.
  require (amount ≤ res.vault) .insufficientFunds
  let s ← credit s dst res.liquidityMint amount
  pure (setReserve s r (some { res with
    accumulatedProgramFees := res.accumulatedProgramFees - amount,
    availableLiquidity := res.availableLiquidity - amount,
    vault := res.vault - amount }))

/-! ## The program's handlers: suppliers -/

/-- `refresh_reserve()` on reserve `r`. -/
def refreshReserve (s : State) (r : ReserveId) : Except Failure State := do
  let res ← getSome (s.reserve r) .accountNotInitialized
  let res ← res.accrueInterest s.slot s.now
  pure (setReserve s r (some res))

/-- The shares a deposit of `amount` is worth before the zero check: the bootstrap mints one
for one less `MINIMUM_SHARES`, every later deposit `amount * total_shares / total_liquidity`. -/
def Reserve.sharesFor (res : Reserve) (amount total : Nat) : Except Failure Nat :=
  if res.shareMintSupply = 0 ∧ total = 0 then
    if minimumShares ≤ amount then pure (amount - minimumShares) else .error .depositTooSmall
  else mulDivFloor amount res.totalShares total

/-- The shares `deposit_reserve_liquidity` mints for `amount`. -/
def Reserve.depositShares (res : Reserve) (amount : Nat) : Except Failure Nat := do
  let total ← res.totalLiquidity
  let shares ← res.sharesFor amount total
  require (0 < shares) .depositTooSmall
  checkU64 shares

/-- The liquidity `redeem_reserve_collateral` pays for `shares`. -/
def Reserve.redeemAmount (res : Reserve) (shares : Nat) : Except Failure Nat := do
  require (0 < res.shareMintSupply) .insufficientReserveLiquidity
  let total ← res.totalLiquidity
  let amount ← mulDivFloor shares total res.totalShares
  checkU64 amount

/-- `deposit_reserve_liquidity(liquidity_amount)`, signed by `signer`, into reserve `r`, from
`signer`'s liquidity account; the shares go to `dst`'s share account. -/
def depositReserveLiquidity (s : State) (signer : Wallet) (r : ReserveId) (dst : Wallet)
    (amount : Nat) : Except Failure State := do
  let res ← getSome (s.reserve r) .accountNotInitialized
  require (0 < amount) .zeroAmount
  require (res.lastUpdateSlot = s.slot) .reserveStale
  let shares ← res.depositShares amount
  let available ← checkU64 (res.availableLiquidity + amount)
  let supply ← checkU64 (res.shareMintSupply + shares)
  -- The transfer into the vault, then `mint_to`.
  let s ← debit s signer res.liquidityMint amount
  require (res.vault + amount < u64Limit) .overflow
  let s ← credit s dst (.share r) shares
  pure (setReserve s r (some { res with
    availableLiquidity := available, shareMintSupply := supply, vault := res.vault + amount }))

/-- `redeem_reserve_collateral(share_amount)`, signed by `signer`, burning from `signer`'s share
account; the liquidity goes to `dst`'s account. -/
def redeemReserveCollateral (s : State) (signer : Wallet) (r : ReserveId) (dst : Wallet)
    (shares : Nat) : Except Failure State := do
  let res ← getSome (s.reserve r) .accountNotInitialized
  require (0 < shares) .zeroAmount
  require (res.lastUpdateSlot = s.slot) .reserveStale
  let amount ← res.redeemAmount shares
  require (amount ≤ res.availableLiquidity) .insufficientReserveLiquidity
  let supply ← checkedSub res.shareMintSupply shares
  -- `burn`, then the transfer out of the vault.
  let s ← debit s signer (.share r) shares
  require (amount ≤ res.vault) .insufficientFunds
  let s ← credit s dst res.liquidityMint amount
  pure (setReserve s r (some { res with
    availableLiquidity := res.availableLiquidity - amount, shareMintSupply := supply,
    vault := res.vault - amount }))

/-! ## The program's handlers: obligations -/

/-- `initialize_obligation()`, signed by `signer`, creating obligation `o` in market `m`. -/
def initializeObligation (s : State) (signer : Wallet) (m : MarketId) (o : ObligationId) :
    Except Failure State := do
  let _ ← getSome (s.market m) .accountNotInitialized
  require (s.obligation o = none) .accountAlreadyInUse
  pure (setObligation s o (some
    { lendingMarket := m, owner := signer, lastUpdateSlot := s.slot, stale := true,
      depositedValue := 0, borrowedValue := 0, allowedBorrowValue := 0,
      unhealthyBorrowValue := 0, deposits := [], borrows := [] }))

/-- The cached values `refresh_obligation` writes. -/
structure Valuation where
  depositedValue : Nat
  borrowedValue : Nat
  allowedBorrowValue : Nat
  unhealthyBorrowValue : Nat
  deriving DecidableEq, Repr

/-- The obligation after a refresh at `slot` that computed `v`. -/
def Obligation.refreshed (ob : Obligation) (v : Valuation) (slot : Nat) : Obligation :=
  { ob with
    depositedValue := v.depositedValue, borrowedValue := v.borrowedValue,
    allowedBorrowValue := v.allowedBorrowValue, unhealthyBorrowValue := v.unhealthyBorrowValue,
    lastUpdateSlot := slot, stale := false }

/-- `read_pair`: the reserve behind an entry, which must be in the obligation's market and
refreshed this slot, and its price. -/
def readPair (s : State) (ob : Obligation) (r : ReserveId) (prices : ReserveId → Except Failure Nat) :
    Except Failure (Reserve × Nat) := do
  let res ← getSome (s.reserve r) .invalidObligationAccount
  require (res.lendingMarket = ob.lendingMarket) .marketMismatch
  require (res.lastUpdateSlot = s.slot) .reserveStale
  let p ← prices r
  pure (res, p)

/-- The deposits loop of `refresh_obligation`: `(deposited, allowed, unhealthy)`. -/
def valueDeposits (s : State) (ob : Obligation) (prices : ReserveId → Except Failure Nat) :
    List (ReserveId × Nat) → Nat × Nat × Nat → Except Failure (Nat × Nat × Nat)
  | [], acc => pure acc
  | (r, shares) :: rest, (dv, av, uv) => do
    let (res, p) ← readPair s ob r prices
    let total ← res.totalLiquidity
    let liquidity ← mulDivFloor shares total res.totalShares
    let liquidity ← checkU64 liquidity
    let value ← marketValue liquidity res.liquidityDecimals p .down
    let dv ← checkU128 (dv + value)
    let a ← mulDivFloor value res.config.loanToValueBps bpsDenominator
    let av ← checkU128 (av + a)
    let u ← mulDivFloor value res.config.liquidationThresholdBps bpsDenominator
    let uv ← checkU128 (uv + u)
    valueDeposits s ob prices rest (dv, av, uv)

/-- The borrows loop of `refresh_obligation`. -/
def valueBorrows (s : State) (ob : Obligation) (prices : ReserveId → Except Failure Nat) :
    List (ReserveId × Nat) → Nat → Except Failure Nat
  | [], acc => pure acc
  | (r, principal) :: rest, bv => do
    let (res, p) ← readPair s ob r prices
    let debt ← mulDivCeil principal res.borrowAccumulationFactor fixedPointScale
    let debt ← checkU64 debt
    let value ← marketValue debt res.liquidityDecimals p .up
    let bv ← checkU128 (bv + value)
    valueBorrows s ob prices rest bv

/-- `refresh_obligation()` on obligation `o`, with the reserves and price feeds of its entries
passed in order; `prices r` is the outcome of `price_scaled` on reserve `r`'s feed. -/
def refreshObligation (s : State) (o : ObligationId) (prices : ReserveId → Except Failure Nat) :
    Except Failure State := do
  let ob ← getSome (s.obligation o) .accountNotInitialized
  let (dv, av, uv) ← valueDeposits s ob prices ob.deposits (0, 0, 0)
  let bv ← valueBorrows s ob prices ob.borrows 0
  pure (setObligation s o (some (ob.refreshed
    { depositedValue := dv, borrowedValue := bv, allowedBorrowValue := av,
      unhealthyBorrowValue := uv } s.slot)))

/-- `Obligation::require_refreshed` -/
def requireRefreshed (s : State) (ob : Obligation) : Except Failure Unit := do
  require (ob.stale = false) .obligationStale
  require (ob.lastUpdateSlot = s.slot) .obligationStale

/-- `close_obligation()`, signed by `signer`. -/
def closeObligation (s : State) (signer : Wallet) (o : ObligationId) : Except Failure State := do
  let ob ← getSome (s.obligation o) .accountNotInitialized
  require (signer = ob.owner) .constraintAddress
  require (ob.deposits = [] ∧ ob.borrows = []) .obligationNotEmpty
  pure (setObligation s o none)

/-- `deposit_obligation_collateral(share_amount)`, signed by `signer`, posting shares of reserve
`r` from `signer`'s share account. -/
def depositObligationCollateral (s : State) (signer : Wallet) (o : ObligationId) (r : ReserveId)
    (amount : Nat) : Except Failure State := do
  let ob ← getSome (s.obligation o) .accountNotInitialized
  require (signer = ob.owner) .constraintAddress
  let res ← getSome (s.reserve r) .accountNotInitialized
  require (res.lendingMarket = ob.lendingMarket) .marketMismatch
  -- `obligation_share_vault`: `init_if_needed`.
  let v := (s.shareVault o r).getD 0
  -- `handle_deposit_obligation_collateral`
  require (0 < amount) .zeroAmount
  let deposits ← upsert ob.deposits r
  let shares ← checkU64 ((lookup deposits r).getD 0 + amount)
  let s ← debit s signer (.share r) amount
  require (v + amount < u64Limit) .overflow
  pure (setObligation (setShareVault s o r (some (v + amount))) o (some { ob with
    deposits := setEntry deposits r shares, stale := true }))

/-- `require_within_borrow_limit_after`: the allowance the withdrawn shares backed, every step
rounded up. -/
def removedAllowed (res : Reserve) (price shares : Nat) : Except Failure Nat := do
  let total ← res.totalLiquidity
  let removedLiquidity ← mulDivCeil shares total res.totalShares
  let removedLiquidity ← checkU64 removedLiquidity
  let removedValue ← marketValue removedLiquidity res.liquidityDecimals price .up
  mulDivCeil removedValue res.config.loanToValueBps bpsDenominator

/-- With debt outstanding, `require_within_borrow_limit_after`: the obligation and reserve were
refreshed this slot and the debt fits under the allowance less what the withdrawn shares backed
(a `saturating_sub`). With no borrows, nothing. -/
def withdrawCheck (s : State) (ob : Obligation) (res : Reserve) (amount : Nat)
    (price : Except Failure Nat) : Except Failure Unit :=
  if ob.borrows = [] then pure () else do
    requireRefreshed s ob
    require (res.lastUpdateSlot = s.slot) .reserveStale
    let p ← price
    let removed ← removedAllowed res p amount
    require (ob.borrowedValue ≤ ob.allowedBorrowValue - removed) .withdrawTooLarge

/-- `withdraw_obligation_collateral(share_amount)`, signed by `signer`, from reserve `r`'s
collateral into `dst`'s share account. `price` is the outcome of `price_scaled` on the reserve's
feed. -/
def withdrawObligationCollateral (s : State) (signer : Wallet) (o : ObligationId) (r : ReserveId)
    (dst : Wallet) (amount : Nat) (price : Except Failure Nat) : Except Failure State := do
  let ob ← getSome (s.obligation o) .accountNotInitialized
  require (signer = ob.owner) .constraintAddress
  let res ← getSome (s.reserve r) .accountNotInitialized
  require (res.lendingMarket = ob.lendingMarket) .marketMismatch
  -- `obligation_share_vault`: must exist.
  let v ← getSome (s.shareVault o r) .accountNotInitialized
  -- `handle_withdraw_obligation_collateral`
  require (0 < amount) .zeroAmount
  let d ← getSome (lookup ob.deposits r) .reserveNotFound
  require (amount ≤ d) .withdrawTooLarge
  withdrawCheck s ob res amount price
  let d' := d - amount
  -- An emptied entry sweeps the whole vault, then closes it.
  let transfer := if d' = 0 then v else amount
  require (transfer ≤ v) .insufficientFunds
  let s ← credit s dst (.share r) transfer
  pure (setObligation (setShareVault s o r (if d' = 0 then none else some (v - amount))) o
    (some { ob with deposits := updateEntry ob.deposits r d', stale := true }))

/-- `borrow_obligation_liquidity(liquidity_amount)`, signed by `signer`, from reserve `r` into
`dst`'s account. `price` is the outcome of `price_scaled` on the reserve's feed. -/
def borrowObligationLiquidity (s : State) (signer : Wallet) (o : ObligationId) (r : ReserveId)
    (dst : Wallet) (amount : Nat) (price : Except Failure Nat) : Except Failure State := do
  let ob ← getSome (s.obligation o) .accountNotInitialized
  require (signer = ob.owner) .constraintAddress
  let res ← getSome (s.reserve r) .accountNotInitialized
  require (res.lendingMarket = ob.lendingMarket) .marketMismatch
  -- `handle_borrow_obligation_liquidity`
  require (0 < amount) .zeroAmount
  requireRefreshed s ob
  require (res.lastUpdateSlot = s.slot) .reserveStale
  let p ← price
  let borrowValue ← marketValue amount res.liquidityDecimals p .up
  let projected ← checkU128 (ob.borrowedValue + borrowValue)
  require (projected ≤ ob.allowedBorrowValue) .borrowTooLarge
  require (amount ≤ res.availableLiquidity) .insufficientReserveLiquidity
  let scaledAdded ← mulDivCeil amount fixedPointScale res.borrowAccumulationFactor
  let principal ← checkU128 (res.borrowedPrincipal + scaledAdded)
  let borrows ← upsert ob.borrows r
  let entry ← checkU128 ((lookup borrows r).getD 0 + scaledAdded)
  -- The transfer out of the vault.
  require (amount ≤ res.vault) .insufficientFunds
  let s ← credit s dst res.liquidityMint amount
  pure (setObligation (setReserve s r (some { res with
      borrowedPrincipal := principal, availableLiquidity := res.availableLiquidity - amount,
      vault := res.vault - amount })) o
    (some { ob with borrows := setEntry borrows r entry, stale := true }))

/-- `repay_obligation_liquidity(liquidity_amount)`, signed by `signer`, paying from `signer`'s
account. -/
def repayObligationLiquidity (s : State) (signer : Wallet) (o : ObligationId) (r : ReserveId)
    (amount : Nat) : Except Failure State := do
  let ob ← getSome (s.obligation o) .accountNotInitialized
  let res ← getSome (s.reserve r) .accountNotInitialized
  require (res.lendingMarket = ob.lendingMarket) .marketMismatch
  -- `handle_repay_obligation_liquidity`
  require (0 < amount) .zeroAmount
  require (res.lastUpdateSlot = s.slot) .reserveStale
  let principal ← getSome (lookup ob.borrows r) .reserveNotFound
  let debt ← mulDivCeil principal res.borrowAccumulationFactor fixedPointScale
  let debt ← checkU64 debt
  let repay := min amount debt
  require (0 < repay) .zeroAmount
  let scaled ← mulDivFloor repay fixedPointScale res.borrowAccumulationFactor
  let removed := min scaled principal
  let reservePrincipal ← checkedSub res.borrowedPrincipal removed
  let available ← checkU64 (res.availableLiquidity + repay)
  -- The transfer into the vault.
  let s ← debit s signer res.liquidityMint repay
  require (res.vault + repay < u64Limit) .overflow
  pure (setObligation (setReserve s r (some { res with
      borrowedPrincipal := reservePrincipal, availableLiquidity := available,
      vault := res.vault + repay })) o
    (some { ob with borrows := updateEntry ob.borrows r (principal - removed), stale := true }))

/-- The share count `liquidate_obligation` seizes for a repayment of `repay` of reserve `rr`
(priced `repayPrice`) out of reserve `cr` (priced `collateralPrice`). -/
def seizeShares (rr cr : Reserve) (repayPrice collateralPrice repay : Nat) : Except Failure Nat := do
  let repayValue ← marketValue repay rr.liquidityDecimals repayPrice .down
  let bonusValue ← mulDivFloor repayValue cr.config.liquidationBonusBps bpsDenominator
  let seizeValue ← checkU128 (repayValue + bonusValue)
  let seizeLiquidity ← valueToAmount seizeValue cr.liquidityDecimals collateralPrice .down
  let total ← cr.totalLiquidity
  let shares ← mulDivFloor seizeLiquidity cr.totalShares (max total 1)
  checkU64 shares

/-- The most one liquidation may repay of a borrow with principal `principal`. -/
def maxRepay (rr : Reserve) (principal : Nat) : Except Failure Nat := do
  let debt ← mulDivCeil principal rr.borrowAccumulationFactor fixedPointScale
  let debt ← checkU64 debt
  let m ← mulDivFloor debt rr.config.closeFactorBps bpsDenominator
  checkU64 m

/-- `liquidate_obligation(liquidity_amount)`, signed by `signer`, repaying reserve `rr` from
`signer`'s account and seizing shares of reserve `cr` into `dst`'s share account. The prices are
the outcomes of `price_scaled` on the two reserves' feeds. -/
def liquidateObligation (s : State) (signer : Wallet) (o : ObligationId) (rr cr : ReserveId)
    (dst : Wallet) (amount : Nat) (repayPrice collateralPrice : Except Failure Nat) :
    Except Failure State := do
  let ob ← getSome (s.obligation o) .accountNotInitialized
  let repayRes ← getSome (s.reserve rr) .accountNotInitialized
  require (repayRes.lendingMarket = ob.lendingMarket) .marketMismatch
  let collRes ← getSome (s.reserve cr) .accountNotInitialized
  require (collRes.lendingMarket = ob.lendingMarket) .marketMismatch
  -- `obligation_collateral_vault`: must exist.
  let v ← getSome (s.shareVault o cr) .accountNotInitialized
  -- `handle_liquidate_obligation`
  require (0 < amount) .zeroAmount
  requireRefreshed s ob
  require (repayRes.lastUpdateSlot = s.slot) .reserveStale
  require (collRes.lastUpdateSlot = s.slot) .reserveStale
  require (ob.unhealthyBorrowValue < ob.borrowedValue) .obligationHealthy
  let rp ← repayPrice
  let cp ← collateralPrice
  let principal ← getSome (lookup ob.borrows rr) .reserveNotFound
  let deposited ← getSome (lookup ob.deposits cr) .reserveNotFound
  let m ← maxRepay repayRes principal
  let repay := min amount m
  require (0 < repay) .zeroAmount
  let seized ← seizeShares repayRes collRes rp cp repay
  require (0 < seized) .zeroAmount
  require (seized ≤ deposited) .liquidationTooLarge
  let scaled ← mulDivFloor repay fixedPointScale repayRes.borrowAccumulationFactor
  let removed := min scaled principal
  let reservePrincipal ← checkedSub repayRes.borrowedPrincipal removed
  let available ← checkU64 (repayRes.availableLiquidity + repay)
  let d' := deposited - seized
  -- The liquidator's repayment into the vault.
  let s ← debit s signer repayRes.liquidityMint repay
  require (repayRes.vault + repay < u64Limit) .overflow
  let s := setReserve s rr (some { repayRes with
    borrowedPrincipal := reservePrincipal, availableLiquidity := available,
    vault := repayRes.vault + repay })
  -- The seized shares out of the collateral vault; an emptied entry sweeps it, then closes it.
  let transfer := if d' = 0 then v else seized
  require (transfer ≤ v) .insufficientFunds
  let s ← credit s dst (.share cr) transfer
  pure (setObligation (setShareVault s o cr (if d' = 0 then none else some (v - seized))) o
    (some { ob with
      borrows := updateEntry ob.borrows rr (principal - removed),
      deposits := updateEntry ob.deposits cr d', stale := true }))

/-! ## What anyone can do outside the program -/

/-- A wallet sends tokens from its account to another wallet's. -/
def transfer (s : State) (src dst : Wallet) (t : Token) (amount : Nat) : Except Failure State := do
  require (src ≠ dst) .accountBorrowFailed
  let s ← debit s src t amount
  credit s dst t amount

/-- A wallet sends tokens straight to a reserve's liquidity vault. -/
def donateReserve (s : State) (src : Wallet) (r : ReserveId) (amount : Nat) : Except Failure State := do
  let res ← getSome (s.reserve r) .accountNotInitialized
  let s ← debit s src res.liquidityMint amount
  require (res.vault + amount < u64Limit) .overflow
  pure (setReserve s r (some { res with vault := res.vault + amount }))

/-- A wallet sends share tokens straight to an obligation's collateral vault. -/
def donateShareVault (s : State) (src : Wallet) (o : ObligationId) (r : ReserveId)
    (amount : Nat) : Except Failure State := do
  let v ← getSome (s.shareVault o r) .accountNotInitialized
  let s ← debit s src (.share r) amount
  require (v + amount < u64Limit) .overflow
  pure (setShareVault s o r (some (v + amount)))

/-- Anyone can create a wallet's token account. -/
def createAta (s : State) (w : Wallet) (t : Token) : Except Failure State := do
  require (s.ata w t = none) .accountAlreadyInUse
  pure (setAta s w t (some 0))

/-- A wallet closes its own empty token account. -/
def closeAta (s : State) (w : Wallet) (t : Token) : Except Failure State := do
  require (s.ata w t = some 0) .accountNotInitialized
  pure (setAta s w t none)

/-- The clock moves to slot `slot` and timestamp `now`. Slots never go back; the timestamp may
move either way. -/
def tick (s : State) (slot now : Nat) : State := { s with slot := slot, now := now }

/-! ## Runs

`W` bounds the wallets, reserves and obligations a run uses, so that a mint's total is a finite
sum: every theorem holds for every `W`. The oracle's answers (`price`) and the cached values a
refresh writes (`v`) are arbitrary: every theorem about runs holds whatever they are. -/

inductive Step (W : Nat) : State → State → Prop
  | initializeLendingMarket {s s'} (signer m) (h : initializeLendingMarket s signer m = .ok s') :
      Step W s s'
  | initializeReserve {s s'} (signer m r mint config) (hr : r < W)
      (h : initializeReserve s signer m r mint config = .ok s') : Step W s s'
  | updateReserveConfig {s s'} (signer r config) (h : updateReserveConfig s signer r config = .ok s') :
      Step W s s'
  | setPrice {s s'} (signer m mint mantissa exponent confidence)
      (h : setPrice s signer m mint mantissa exponent confidence = .ok s') : Step W s s'
  | collectProgramFees {s s'} (signer r dst) (h : collectProgramFees s signer r dst = .ok s') :
      Step W s s'
  | refreshReserve {s s'} (r) (h : refreshReserve s r = .ok s') : Step W s s'
  | depositReserveLiquidity {s s'} (signer r dst amount)
      (h : depositReserveLiquidity s signer r dst amount = .ok s') : Step W s s'
  | redeemReserveCollateral {s s'} (signer r dst shares)
      (h : redeemReserveCollateral s signer r dst shares = .ok s') : Step W s s'
  | initializeObligation {s s'} (signer m o) (ho : o < W)
      (h : initializeObligation s signer m o = .ok s') : Step W s s'
  /-- `refresh_obligation`, writing any values whatever: `refreshObligation_step` shows the real
  handler is a case of it. -/
  | refreshObligation {s} (o ob) (v : Valuation) (h : s.obligation o = some ob) :
      Step W s (setObligation s o (some (ob.refreshed v s.slot)))
  | closeObligation {s s'} (signer o) (h : closeObligation s signer o = .ok s') : Step W s s'
  | depositObligationCollateral {s s'} (signer o r amount)
      (h : depositObligationCollateral s signer o r amount = .ok s') : Step W s s'
  | withdrawObligationCollateral {s s'} (signer o r dst amount price)
      (h : withdrawObligationCollateral s signer o r dst amount price = .ok s') : Step W s s'
  | borrowObligationLiquidity {s s'} (signer o r dst amount price)
      (h : borrowObligationLiquidity s signer o r dst amount price = .ok s') : Step W s s'
  | repayObligationLiquidity {s s'} (signer o r amount)
      (h : repayObligationLiquidity s signer o r amount = .ok s') : Step W s s'
  | liquidateObligation {s s'} (signer o rr cr dst amount repayPrice collateralPrice)
      (h : liquidateObligation s signer o rr cr dst amount repayPrice collateralPrice = .ok s') :
      Step W s s'
  | transfer {s s'} (src dst t amount) (h : transfer s src dst t amount = .ok s') : Step W s s'
  | donateReserve {s s'} (src r amount) (h : donateReserve s src r amount = .ok s') : Step W s s'
  | donateShareVault {s s'} (src o r amount) (h : donateShareVault s src o r amount = .ok s') :
      Step W s s'
  | createAta {s s'} (w t) (hw : w < W) (h : createAta s w t = .ok s') : Step W s s'
  | closeAta {s s'} (w t) (h : closeAta s w t = .ok s') : Step W s s'
  | tick {s} (slot now) (h : s.slot ≤ slot) : Step W s (tick s slot now)

inductive Reachable (W : Nat) (s₀ : State) : State → Prop
  | init : Reachable W s₀ s₀
  | step {s s'} : Reachable W s₀ s → Step W s s' → Reachable W s₀ s'

/-! ## Sums -/

def sumTo : Nat → (Nat → Nat) → Nat
  | 0, _ => 0
  | n + 1, f => sumTo n f + f n

/-- A reserve's liquidity vault's balance of `t`. -/
def vaultOf (o : Option Reserve) (t : Token) : Nat :=
  match o with
  | some res => if res.liquidityMint = t then res.vault else 0
  | none => 0

/-- Every token of `t` held in the first `W` obligations' collateral vaults. -/
def collateralOf (W : Nat) (s : State) : Token → Nat
  | .liq _ => 0
  | .share r => sumTo W (fun o => (s.shareVault o r).getD 0)

/-- Every token of `t` held in the first `W` wallets' accounts, the first `W` reserves'
liquidity vaults, and the first `W` obligations' collateral vaults. -/
def total (W : Nat) (s : State) (t : Token) : Nat :=
  sumTo W (fun w => (s.ata w t).getD 0) + sumTo W (fun r => vaultOf (s.reserve r) t) +
    collateralOf W s t

/-- How many tokens of `t` the program has minted: a reserve's `share_mint_supply` for its share
token, nothing for a liquidity token. -/
def minted (s : State) : Token → Nat
  | .liq _ => 0
  | .share r =>
    match s.reserve r with
    | some res => res.shareMintSupply
    | none => 0

/-- `ceil(principal * factor / FIXED_POINT_SCALE)`: a borrow's live debt, as
`current_borrowed_amount` computes it. -/
def debtOf (principal factor : Nat) : Nat :=
  (principal * factor + (fixedPointScale - 1)) / fixedPointScale

end Lending
