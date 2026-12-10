import Fundraiser

/-!
# The model reproduces the Rust tests' outcomes

Each `#guard` replays a scenario from `anchor/programs/fundraiser/tests/test_fundraiser.rs` on the
Lean model and checks the balances, fundraiser fields or error that test asserts. `lake build`
fails if any check fails. Where a test mints tokens straight into the vault, the model has a
`payer` wallet send them with `donate`.
-/

namespace Fundraiser.Tests

def maker : Wallet := 0
def payer : Wallet := 1
/-- The contributors `create_funded_contributor` makes. -/
def c1 : Wallet := 2
def c2 : Wallet := 3
def c3 : Wallet := 4
def c4 : Wallet := 5
def c5 : Wallet := 6
def mint : Mint := 0

def oneToken : Nat := 10 ^ 6
def amountToRaise : Nat := 30 * oneToken
def contribution : Nat := 4 * oneToken
def durationDays : Nat := 7
def startingBalance : Nat := 20 * oneToken

/-- `full_setup` and `create_funded_contributor`: a 6-decimal mint, each contributor's ATA holds
20 tokens, and the payer holds plenty to send into vaults. -/
def start : State where
  ata w m :=
    if m ≠ mint then none
    else if w = payer then some (1000 * oneToken)
    else if w = c1 ∨ w = c2 ∨ w = c3 ∨ w = c4 ∨ w = c5 then some startingBalance
    else none
  fundraiser _ := none
  contribution _ _ := none
  now := 1700000000
  decimals _ := 6

def andThen (r : Except Failure State) (f : State → Except Failure State) : Except Failure State :=
  match r with
  | .ok s => f s
  | .error e => .error e

def warp (days : Nat) (s : State) : Except Failure State :=
  .ok (tick s (s.now + days * secondsPerDay))

def failure (r : Except Failure State) : Option Failure :=
  match r with
  | .ok _ => none
  | .error e => some e

def bal (r : Except Failure State) (w : Wallet) : Option Nat :=
  match r with
  | .ok s => s.ata w mint
  | .error _ => none

def fund (r : Except Failure State) : Option Fundraiser :=
  match r with
  | .ok s => s.fundraiser maker
  | .error _ => none

def vault (r : Except Failure State) : Option Nat := (fund r).map (·.vault)
def current (r : Except Failure State) : Option Nat := (fund r).map (·.current)
def opened (r : Except Failure State) : Option Nat := (fund r).map (·.openContributions)
def claimed (r : Except Failure State) : Option Bool := (fund r).map (·.claimed)

def contrib (r : Except Failure State) (c : Wallet) : Option Nat :=
  match r with
  | .ok s => s.contribution maker c
  | .error _ => none

/-- Whether the run succeeded and left no fundraiser at the maker. -/
def noFundraiser (r : Except Failure State) : Bool :=
  match r with
  | .ok s => (s.fundraiser maker).isNone
  | .error _ => false

def init (s : State) := initializeFundraiser s maker mint amountToRaise durationDays
def initialized := init start

/-- `fund_to_target`: three contributions of 12, 10 and 8 tokens. -/
def fundToTarget (r : Except Failure State) :=
  andThen (andThen (andThen r (contribute · c1 maker (12 * oneToken)))
    (contribute · c2 maker (10 * oneToken))) (contribute · c3 maker (8 * oneToken))

def claim (s : State) := checkContributions s maker maker
def closeAll (r : Except Failure State) :=
  andThen (andThen (andThen r (closeContribution · c1 maker)) (closeContribution · c2 maker))
    (closeContribution · c3 maker)

-- `test_initialize_fundraiser`
#guard (fund initialized).map (·.target) == some amountToRaise
#guard current initialized == some 0
#guard (fund initialized).map (·.duration) == some durationDays
#guard claimed initialized == some false
#guard opened initialized == some 0
#guard vault initialized == some 0

-- `test_initialize_below_minimum_target_fails`
def belowMinimum := initializeFundraiser start maker mint (3 * oneToken - 1) durationDays
#guard failure belowMinimum == some .invalidAmount

-- `test_contribute_inside_window_succeeds`
def oneDayIn := andThen (andThen initialized (warp 1)) (contribute · c1 maker contribution)
#guard vault oneDayIn == some contribution
#guard bal oneDayIn c1 == some (startingBalance - contribution)
#guard current oneDayIn == some contribution
#guard opened oneDayIn == some 1
#guard contrib oneDayIn c1 == some contribution

-- `test_contributions_accumulate_in_one_contribution`
def twice := andThen (andThen (andThen initialized (contribute · c1 maker (5 * oneToken)))
  (warp 1)) (contribute · c1 maker (3 * oneToken))
#guard contrib twice c1 == some (8 * oneToken)
#guard current twice == some (8 * oneToken)
#guard opened twice == some 1

-- `test_contribute_after_deadline_fails`
def afterDeadline := andThen initialized (warp durationDays)
#guard failure (andThen afterDeadline (contribute · c1 maker oneToken)) == some .fundraiserEnded
#guard vault afterDeadline == some 0
#guard bal afterDeadline c1 == some startingBalance

-- `test_contribute_below_one_major_unit_fails`
#guard failure (andThen initialized (contribute · c1 maker (oneToken - 1))) ==
  some .contributionTooSmall

-- `test_refund_before_deadline_fails`
def oneTokenIn := andThen initialized (contribute · c1 maker oneToken)
def dayShort := andThen oneTokenIn (warp (durationDays - 1))
#guard failure (andThen dayShort (refund · c1 maker)) == some .fundraiserNotEnded
#guard vault dayShort == some oneToken
#guard current dayShort == some oneToken

-- `test_refund_after_deadline_target_not_met_succeeds` and `test_anyone_can_refund_a_contributor`
-- (the model's `refund` takes no signer)
def contributed4 := andThen initialized (contribute · c1 maker contribution)
def refunded := andThen (andThen contributed4 (warp durationDays)) (refund · c1 maker)
#guard vault refunded == some 0
#guard bal refunded c1 == some startingBalance
#guard current refunded == some 0
#guard opened refunded == some 0
#guard contrib refunded c1 == none
#guard failure refunded == none

-- `test_refund_when_target_met_fails`
def metAndEnded := andThen (fundToTarget initialized) (warp durationDays)
#guard failure (andThen metAndEnded (refund · c1 maker)) == some .targetMet
#guard vault metAndEnded == some amountToRaise

-- `test_check_contributions_success_pays_maker_and_marks_claimed`
def claimedRaise := andThen (fundToTarget initialized) claim
#guard bal claimedRaise maker == some amountToRaise
#guard vault claimedRaise == some 0
#guard claimed claimedRaise == some true
#guard opened claimedRaise == some 3

-- `test_second_claim_fails`: a donation after the claim does not allow a second claim.
def donatedAfterClaim := andThen claimedRaise (donate · payer maker oneToken)
#guard failure (andThen donatedAfterClaim claim) == some .fundraiserClaimed
#guard bal donatedAfterClaim maker == some amountToRaise

-- `test_contribute_after_claim_fails`
def lateContribution := andThen claimedRaise (warp 1)
#guard failure (andThen lateContribution (contribute · c4 maker contribution)) ==
  some .fundraiserClaimed
#guard bal lateContribution c4 == some startingBalance

-- `test_check_contributions_ignores_direct_vault_donations`
def donatedTarget := andThen initialized (donate · payer maker amountToRaise)
#guard failure (andThen donatedTarget claim) == some .targetNotMet
#guard claimed donatedTarget == some false

-- `test_close_contribution_after_claim_returns_rent` (rent is not modelled)
def closedOne := andThen claimedRaise (closeContribution · c1 maker)
#guard contrib closedOne c1 == none
#guard opened closedOne == some 2

-- `test_anyone_can_close_contribution_accounts_after_claim`
#guard opened (closeAll claimedRaise) == some 0

-- `test_close_contribution_before_claim_fails`
#guard failure (andThen contributed4 (closeContribution · c1 maker)) == some .fundraiserNotClaimed
#guard contrib contributed4 c1 == some contribution

-- `test_close_fundraiser_after_failed_raise_allows_a_new_raise`
def retired := andThen refunded (closeFundraiser · maker maker)
#guard noFundraiser retired
def raisedAgain := andThen retired init
#guard current raisedAgain == some 0
#guard (fund raisedAgain).map (·.target) == some amountToRaise
#guard vault raisedAgain == some 0

-- `test_close_fundraiser_before_deadline_fails`
def earlyClose := andThen initialized (warp (durationDays - 1))
#guard failure (andThen earlyClose (closeFundraiser · maker maker)) == some .fundraiserNotEnded
#guard (fund earlyClose).isSome

-- `test_close_fundraiser_with_unrefunded_contributions_fails`
def unrefunded := andThen contributed4 (warp durationDays)
#guard failure (andThen unrefunded (closeFundraiser · maker maker)) == some .refundsOutstanding
#guard vault unrefunded == some contribution

-- `test_close_fundraiser_when_target_met_but_unclaimed_fails`
#guard failure (andThen metAndEnded (closeFundraiser · maker maker)) == some .targetMet
#guard vault metAndEnded == some amountToRaise

-- `test_close_fundraiser_with_open_contributions_fails`
def oneLeft := andThen (andThen claimedRaise (closeContribution · c2 maker))
  (closeContribution · c3 maker)
#guard failure (andThen oneLeft (closeFundraiser · maker maker)) == some .contributionsOpen
#guard (fund oneLeft).isSome

-- `test_reinitialize_with_open_contributions_fails`
#guard failure (andThen claimedRaise init) == some .accountAlreadyInUse
#guard claimed claimedRaise == some true

-- `test_stale_contribution_cannot_refund_from_next_raise`
def secondRaise := andThen (andThen (andThen (closeAll claimedRaise)
  (closeFundraiser · maker maker)) init) (fun s =>
    andThen (andThen (contribute s c4 maker contribution) (contribute · c5 maker contribution))
      (warp durationDays))
#guard failure (andThen secondRaise (refund · c1 maker)) == some .accountNotInitialized
#guard vault secondRaise == some (2 * contribution)
def secondRefunded := andThen (andThen secondRaise (refund · c4 maker)) (refund · c5 maker)
#guard bal secondRefunded c4 == some startingBalance
#guard bal secondRefunded c5 == some startingBalance
#guard current secondRefunded == some 0
#guard opened secondRefunded == some 0

-- `test_close_fundraiser_after_claim_allows_a_new_raise`
def closedAfterClaim := andThen (closeAll claimedRaise) (closeFundraiser · maker maker)
#guard noFundraiser closedAfterClaim
#guard claimed (andThen closedAfterClaim init) == some false
#guard current (andThen closedAfterClaim init) == some 0

-- `test_close_fundraiser_sweeps_direct_donations_to_maker`
def swept := andThen (andThen (andThen initialized (donate · payer maker (5 * oneToken)))
  (warp durationDays)) (closeFundraiser · maker maker)
#guard bal swept maker == some (5 * oneToken)
#guard noFundraiser swept

end Fundraiser.Tests
