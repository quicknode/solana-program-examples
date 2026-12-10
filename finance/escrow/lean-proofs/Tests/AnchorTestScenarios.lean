import Escrow

/-!
# The model reproduces the Rust tests' outcomes

Each `#guard` replays a scenario from `anchor/programs/escrow/tests/test_escrow.rs` on the Lean
model and checks the balances or the error that test asserts. `lake build` fails if any check
fails.
-/

namespace Escrow.Tests

def alice : Wallet := 0
def bob : Wallet := 1
def usdc : Mint := 0
def tslax : Mint := 1

def oneUsdc : Nat := 10 ^ 6
def oneTslax : Nat := 10 ^ 8
def usdcOffered : Nat := 250 * oneUsdc
def tslaxWanted : Nat := oneTslax

/-- `setup`: Alice and Bob hold 1,000 USDC each and Bob holds 1 TSLAx. -/
def start : State where
  ata w m :=
    if w = alice ∧ m = usdc then some (1000 * oneUsdc)
    else if w = bob ∧ m = usdc then some (1000 * oneUsdc)
    else if w = bob ∧ m = tslax then some oneTslax
    else none
  offer _ _ := none

def bal (r : Except Failure State) (w : Wallet) (m : Mint) : Option Nat :=
  match r with
  | .ok s => s.ata w m
  | .error _ => none

def failure (r : Except Failure State) : Option Failure :=
  match r with
  | .ok _ => none
  | .error e => some e

def andThen (r : Except Failure State) (f : State → Except Failure State) : Except Failure State :=
  match r with
  | .ok s => f s
  | .error e => .error e

def vault (r : Except Failure State) (w : Wallet) (id : Nat) : Option Nat :=
  match r with
  | .ok s => (s.offer w id).map (·.vault)
  | .error _ => none

-- `test_take_offer`: Alice offers 250 USDC for 1 TSLAx and Bob takes it.
def made := makeOffer start alice 2 usdc tslax usdcOffered tslaxWanted
#guard vault made alice 2 == some usdcOffered
def taken := andThen made (takeOffer · bob alice 2 usdcOffered tslaxWanted)
#guard bal taken bob usdc == some (1000 * oneUsdc + usdcOffered)
#guard bal taken bob tslax == some 0
#guard bal taken alice tslax == some tslaxWanted
#guard bal taken alice usdc == some (1000 * oneUsdc - usdcOffered)
#guard vault taken alice 2 == none

-- `test_cancel_offer`: Alice makes an offer, cancels it and has her USDC back.
def cancelled := andThen (makeOffer start alice 3 usdc tslax usdcOffered tslaxWanted)
  (cancelOffer · alice alice 3)
#guard bal cancelled alice usdc == some (1000 * oneUsdc)
#guard vault cancelled alice 3 == none

-- `test_cancel_offer_rejects_non_maker`: Bob cannot cancel Alice's offer.
#guard failure (andThen made (cancelOffer · bob alice 2)) == some .constraintAddress

-- `test_make_offer_rejects_zero_offered_amount` and `..._zero_wanted_amount`
#guard failure (makeOffer start alice 4 usdc tslax 0 tslaxWanted) == some .zeroAmount
#guard failure (makeOffer start alice 4 usdc tslax usdcOffered 0) == some .zeroAmount

-- `test_make_offer_rejects_same_mint`
#guard failure (makeOffer start alice 4 usdc usdc usdcOffered usdcOffered) == some .accountBorrowFailed

-- `test_take_offer_rejects_switched_offer`: Alice cancels and re-makes offer 8 with 1 USDC in
-- the vault; Bob's take, signed for 250 USDC, fails and moves nothing.
def switched := andThen (andThen (makeOffer start alice 8 usdc tslax usdcOffered tslaxWanted)
  (cancelOffer · alice alice 8)) (makeOffer · alice 8 usdc tslax oneUsdc tslaxWanted)
#guard failure (andThen switched (takeOffer · bob alice 8 usdcOffered tslaxWanted)) == some .offerTermsChanged
#guard bal switched bob tslax == some oneTslax
#guard bal switched alice tslax == some 0
#guard vault switched alice 8 == some oneUsdc

-- `test_take_offer_rejects_switched_offer_wanting_more_token_b`: the re-made offer wants 2 TSLAx.
def switchedMore := andThen (andThen (makeOffer start alice 8 usdc tslax usdcOffered tslaxWanted)
  (cancelOffer · alice alice 8)) (makeOffer · alice 8 usdc tslax usdcOffered (2 * tslaxWanted))
#guard failure (andThen switchedMore (takeOffer · bob alice 8 usdcOffered tslaxWanted)) == some .offerTermsChanged

end Escrow.Tests
