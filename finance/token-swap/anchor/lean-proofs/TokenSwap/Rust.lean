/-!
# Rust integer semantics

The program does its money math on `u64` and `u128` with checked operations. Each checked
operation here returns `.error .mathOverflow` exactly where the Rust one returns `None` (and the
handler maps it to `AmmError::MathOverflow`). Values are `Nat`; the bounds are explicit.
-/

namespace TokenSwap

/-- One more than `u64::MAX`. -/
def u64Limit : Nat := 2 ^ 64
/-- One more than `u128::MAX`. -/
def u128Limit : Nat := 2 ^ 128

/-- Why a handler fails: the program's `AmmError` variants the model reaches, plus
`tokenProgram` for a failed token-program CPI (an insufficient balance in the account a
transfer or burn debits, or a balance or supply that would pass `u64::MAX`). -/
inductive Failure where
  | insufficientBalance
  | mathOverflow
  | emptyPoolReserve
  | slippageExceeded
  | invariantViolated
  | depositAmountTooSmall
  | depositTooSmall
  | depositBelowMinimum
  | withdrawalBelowMinimum
  | emptyInitialDeposit
  | nothingToClaim
  | tokenProgram
  deriving DecidableEq, Repr

abbrev Result := Except Failure

/-- `a.checked_mul(b)` on `u128`. -/
def mul128 (a b : Nat) : Result Nat :=
  if a * b < u128Limit then .ok (a * b) else .error .mathOverflow

/-- `a.checked_add(b)` on `u128`. -/
def add128 (a b : Nat) : Result Nat :=
  if a + b < u128Limit then .ok (a + b) else .error .mathOverflow

/-- `a.checked_add(b)` on `u64`. -/
def add64 (a b : Nat) : Result Nat :=
  if a + b < u64Limit then .ok (a + b) else .error .mathOverflow

/-- `a.checked_sub(b)` on `u64`. -/
def sub64 (a b : Nat) : Result Nat :=
  if b ≤ a then .ok (a - b) else .error .mathOverflow

/-- `a.checked_div(b)`: fails only on division by zero. -/
def checkedDiv (a b : Nat) : Result Nat :=
  if b = 0 then .error .mathOverflow else .ok (a / b)

/-- `u64::try_from(a)`. -/
def toU64 (a : Nat) : Result Nat :=
  if a < u64Limit then .ok a else .error .mathOverflow

/-- `a.div_ceil(b)` for `b > 0` (Rust's `div_ceil` never overflows). -/
def divCeil (a b : Nat) : Nat := (a + b - 1) / b

/-- `require!(condition, error)`. -/
def require (condition : Prop) [Decidable condition] (failure : Failure) : Result Unit :=
  if condition then .ok () else .error failure

/-! ## Token-program effects on one balance -/

/-- A transfer or burn out of an account holding `balance`. -/
def debit (balance amount : Nat) : Result Nat :=
  if amount ≤ balance then .ok (balance - amount) else .error .tokenProgram

/-- A transfer or mint into an account holding `balance` (or onto a mint's supply). -/
def credit (balance amount : Nat) : Result Nat :=
  if balance + amount < u64Limit then .ok (balance + amount) else .error .tokenProgram

end TokenSwap
