import TokenSwap.Rust

/-!
# Constants and the first deposit's arithmetic

Mirrors `constants.rs` and the pure functions in `liquidity.rs`.
-/

namespace TokenSwap

/-- `MINIMUM_LIQUIDITY`: LP units withheld from the creator's first deposit and never minted. -/
def MINIMUM_LIQUIDITY : Nat := 100

/-- `BASIS_POINTS_DIVISOR`. -/
def BPS : Nat := 10_000

/-- The loop in `integer_sqrt`: `while y < x { x = y; y = (x + n / x) / 2 }`, then `x`. -/
def sqrtLoop (n x y : Nat) : Nat :=
  if y < x then sqrtLoop n y ((y + n / y) / 2) else x
termination_by x

/-- `integer_sqrt`: Newton's method on `u128`, starting from `x = n`, `y = n.div_ceil(2)`. -/
def integerSqrt (n : Nat) : Nat :=
  if n < 2 then n else sqrtLoop n n (divCeil n 2)

/-- `initial_lp_amount`: the LP tokens minted to a pool's creator,
`sqrt(amount_a * amount_b) - MINIMUM_LIQUIDITY`. -/
def initialLpAmount (amountA amountB : Nat) : Result Nat := do
  let product ← mul128 amountA amountB
  let sqrtProduct ← toU64 (integerSqrt product)
  if sqrtProduct ≤ MINIMUM_LIQUIDITY then throw .depositTooSmall
  sub64 sqrtProduct MINIMUM_LIQUIDITY

end TokenSwap
