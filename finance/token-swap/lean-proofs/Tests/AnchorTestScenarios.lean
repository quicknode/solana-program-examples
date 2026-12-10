import TokenSwap

/-!
# The model reproduces the Rust tests' numbers

Each `#guard` replays a scenario from `anchor/programs/token-swap/tests/test_swap.rs` on the Lean
model and checks the balances that test asserts. `lake build` fails if any check fails.
-/

namespace TokenSwap.Tests

def one : Nat := 1_000_000

/-- `test_pool_creation_cannot_be_front_run`: Maria opens a pool with 400 ACME and 900 USDC;
Mallory deposits 400 ACME and 100 USDC at a hostile ratio and is clamped to Maria's price.
Returns (ACME taken from Mallory, pool A, pool B, Mallory's LP tokens). -/
def frontRun : Option (Nat × Nat × Nat × Nat) :=
  match initializePool ⟨400 * one, 900 * one, 0⟩ (400 * one) (900 * one) with
  | .ok (pool, _) =>
    match depositLiquidity pool ⟨400 * one, 100 * one, 0⟩ (400 * one) (100 * one) 0 with
    | .ok (pool', mallory) => some (400 * one - mallory.a, pool'.vaultA, pool'.vaultB, mallory.lp)
    | .error _ => none
  | .error _ => none

#guard frontRun == some (44_444_444, 444_444_444, 1_000 * one, 66_666_666)

/-- `test_claim_admin_fees`: a 5% fee with a 1667 bps admin share, on a 4,000,000 / 1,000,000
pool. Returns the admin's claim after a 1,000,000 swap, and after a further 500,000 swap and a
claim in between. -/
def adminFees : Option (Nat × Nat) :=
  let config : Config := ⟨500, 1667⟩
  match initializePool ⟨4_000_000, 1_000_000, 0⟩ 4_000_000 1_000_000 with
  | .ok (pool, _) =>
    match swapTokens config pool ⟨1_000_000, 0, 0⟩ true 1_000_000 0 with
    | .ok (pool, _) =>
      match claimAdminFees pool ⟨0, 0, 0⟩ with
      | .ok (pool, admin) =>
        match swapTokens config pool ⟨500_000, 0, 0⟩ true 500_000 0 with
        | .ok (pool, _) =>
          match claimAdminFees pool admin with
          | .ok (_, admin') => some (admin.a, admin'.a - admin.a)
          | .error _ => none
        | .error _ => none
      | .error _ => none
    | .error _ => none
  | .error _ => none

#guard adminFees == some (8_335, 4_168)

-- `initial_lp_amount` withholds `MINIMUM_LIQUIDITY`: 2,000,000 of each token mints
-- 2,000,000 − 100 LP tokens.
#guard (initialLpAmount 2_000_000 2_000_000).toOption == some (2_000_000 - MINIMUM_LIQUIDITY)

-- A first deposit whose square root is at most `MINIMUM_LIQUIDITY` is refused.
#guard match initialLpAmount 100 100 with
  | .error .depositTooSmall => true
  | _ => false

-- `integer_sqrt` at the top of `u128`.
#guard integerSqrt (2 ^ 128 - 1) == 2 ^ 64 - 1

end TokenSwap.Tests
