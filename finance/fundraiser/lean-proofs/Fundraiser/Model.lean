/-!
# A model of the fundraiser program

A hand-written Lean model of the Anchor v2 program in `../anchor/programs/fundraiser/src/`. Each
handler follows the Rust statement by statement: first the checks the account constraints make,
in the order of the fields in the `*AccountConstraints` struct, then the handler body.

Token accounts are modelled by their balances. A wallet's associated token account (ATA) for a
mint is `State.ata wallet mint`: `none` if it does not exist, `some balance` if it does. The
program only uses ATAs, so other token accounts a wallet may hold are not modelled.

A fundraiser is `State.fundraiser maker`, at the PDA with seeds `"fundraiser"` and the maker. Its
vault, the fundraiser PDA's ATA for the mint it raises, exists exactly while the fundraiser does,
so its balance is stored in the fundraiser. A contribution is `State.contribution maker
contributor`, at the PDA with seeds `"contribution"`, the fundraiser's address and the
contributor. The maker fixes the fundraiser's address, so the maker and the contributor fix the
contribution's. Its value is the stored `amount`.
-/

namespace Fundraiser

/-- A token account's balance, and every `u64` field, is below `2 ^ 64`. -/
def u64Limit : Nat := 2 ^ 64

/-- `Fundraiser.open_contributions` is a `u32`. -/
def u32Limit : Nat := 2 ^ 32

/-- `SECONDS_TO_DAYS` -/
def secondsPerDay : Nat := 86400

/-- `MIN_AMOUNT_TO_RAISE`, in major units. -/
def minAmountToRaise : Nat := 3

/-- Why an instruction fails. -/
inductive Failure
  /-- `FundraiserError::TargetNotMet` -/
  | targetNotMet
  /-- `FundraiserError::TargetMet` -/
  | targetMet
  /-- `FundraiserError::ContributionTooSmall` -/
  | contributionTooSmall
  /-- `FundraiserError::FundraiserNotEnded` -/
  | fundraiserNotEnded
  /-- `FundraiserError::FundraiserEnded` -/
  | fundraiserEnded
  /-- `FundraiserError::InvalidAmount` -/
  | invalidAmount
  /-- `FundraiserError::RefundsOutstanding` -/
  | refundsOutstanding
  /-- `FundraiserError::MathOverflow` -/
  | mathOverflow
  /-- `FundraiserError::FundraiserClaimed` -/
  | fundraiserClaimed
  /-- `FundraiserError::FundraiserNotClaimed` -/
  | fundraiserNotClaimed
  /-- `FundraiserError::ContributionsOpen` -/
  | contributionsOpen
  /-- The `seeds` constraint does not hold: the signer is not the fundraiser's maker. -/
  | constraintSeeds
  /-- One mutable account loaded into two slots of the same instruction. -/
  | accountBorrowFailed
  /-- An account the instruction requires does not exist. -/
  | accountNotInitialized
  /-- `init` of an account that already exists. -/
  | accountAlreadyInUse
  /-- The token program refuses a transfer larger than the source's balance. -/
  | insufficientFunds
  /-- The token program refuses a transfer that would take the destination past `u64::MAX`. -/
  | overflow
  deriving DecidableEq, Repr

abbrev Wallet := Nat
abbrev Mint := Nat

/-- A fundraiser account, with its vault's balance. -/
structure Fundraiser where
  /-- `Fundraiser.mint_to_raise` -/
  mint : Mint
  /-- `Fundraiser.amount_to_raise` -/
  target : Nat
  /-- `Fundraiser.current_amount` -/
  current : Nat
  /-- `Fundraiser.time_started` -/
  start : Nat
  /-- `Fundraiser.duration`, in days. -/
  duration : Nat
  /-- `Fundraiser.claimed` -/
  claimed : Bool
  /-- `Fundraiser.open_contributions` -/
  openContributions : Nat
  /-- The vault's balance. -/
  vault : Nat
  deriving DecidableEq, Repr

structure State where
  ata : Wallet → Mint → Option Nat
  /-- The fundraiser at the PDA of each maker. -/
  fundraiser : Wallet → Option Fundraiser
  /-- The stored `amount` of the contribution at each maker's fundraiser and contributor. -/
  contribution : Wallet → Wallet → Option Nat
  /-- The clock's `unix_timestamp`. -/
  now : Nat
  /-- Each mint's `decimals`. -/
  decimals : Mint → Nat

/-- `elapsed_days`: whole days since the fundraiser started. `reachable_inv` shows `start ≤ now`
(`FundraiserInv.startLeNow`), so the Rust's `checked_sub` never fails and its `i64` division is
this `Nat` division. -/
def elapsedDays (s : State) (f : Fundraiser) : Nat := (s.now - f.start) / secondsPerDay

/-- `one_major_unit = 10 ^ decimals`. -/
def oneMajorUnit (s : State) (m : Mint) : Nat := 10 ^ s.decimals m

/-- `open_contributions` after a contribution: one more if the contribution account is new. The
Rust tests `bump == 0`, which holds exactly when `init_if_needed` has just created the account
if the canonical bump it stores afterwards is never 0, as the model assumes. -/
def openedAfter (n : Nat) (prior : Option Nat) : Nat :=
  match prior with
  | none => n + 1
  | some _ => n

/-! ## Updates -/

def setAta (s : State) (w : Wallet) (m : Mint) (v : Option Nat) : State :=
  { s with ata := fun w' m' => if w' = w ∧ m' = m then v else s.ata w' m' }

def setFundraiser (s : State) (w : Wallet) (f : Option Fundraiser) : State :=
  { s with fundraiser := fun w' => if w' = w then f else s.fundraiser w' }

def setContribution (s : State) (w c : Wallet) (v : Option Nat) : State :=
  { s with contribution := fun w' c' => if w' = w ∧ c' = c then v else s.contribution w' c' }

/-- `init_if_needed` on an ATA: create it, empty, if it does not exist. -/
def createIfNeeded (s : State) (w : Wallet) (m : Mint) : State :=
  match s.ata w m with
  | none => setAta s w m (some 0)
  | some _ => s

/-- The token program's side of a transfer out of an ATA. -/
def debit (s : State) (w : Wallet) (m : Mint) (amount : Nat) : Except Failure State :=
  match s.ata w m with
  | none => .error .accountNotInitialized
  | some b => if amount ≤ b then .ok (setAta s w m (some (b - amount))) else .error .insufficientFunds

/-- The token program's side of a transfer into an ATA. -/
def credit (s : State) (w : Wallet) (m : Mint) (amount : Nat) : Except Failure State :=
  match s.ata w m with
  | none => .error .accountNotInitialized
  | some b => if b + amount < u64Limit then .ok (setAta s w m (some (b + amount))) else .error .overflow

/-! ## The program's handlers -/

/-- `initialize_fundraiser(amount, duration)`, signed by `maker`, raising `mint`. -/
def initializeFundraiser (s : State) (maker : Wallet) (mint : Mint) (amount duration : Nat) :
    Except Failure State :=
  -- `fundraiser`: `init`.
  match s.fundraiser maker with
  | some _ => .error .accountAlreadyInUse
  | none =>
  -- `vault`: `init`. The model assumes it can create the vault (see the README).
  -- `handle_initialize_fundraiser`
  if ¬ oneMajorUnit s mint < u64Limit then .error .mathOverflow else
  if ¬ minAmountToRaise * oneMajorUnit s mint < u64Limit then .error .mathOverflow else
  if ¬ minAmountToRaise * oneMajorUnit s mint ≤ amount then .error .invalidAmount else
  .ok (setFundraiser s maker (some
    { mint, target := amount, current := 0, start := s.now, duration, claimed := false,
      openContributions := 0, vault := 0 }))

/-- `contribute(amount)`, signed by `contributor`, to the fundraiser at `maker`. -/
def contribute (s : State) (contributor maker : Wallet) (amount : Nat) : Except Failure State :=
  -- `fundraiser`: must exist; `mint_to_raise` is its mint by `address = fundraiser.mint_to_raise`.
  match s.fundraiser maker with
  | none => .error .accountNotInitialized
  | some f =>
  -- `contribution`: `init_if_needed`. An absent contribution is created with `amount = 0` and
  -- `bump = 0`.
  let prior := s.contribution maker contributor
  -- `contributor_ata`: an existing ATA. `vault` exists with the fundraiser.
  match s.ata contributor f.mint with
  | none => .error .accountNotInitialized
  | some _ =>
  -- `handle_contribute`
  if ¬ oneMajorUnit s f.mint < u64Limit then .error .mathOverflow else
  if ¬ oneMajorUnit s f.mint ≤ amount then .error .contributionTooSmall else
  if f.claimed then .error .fundraiserClaimed else
  if ¬ elapsedDays s f < f.duration then .error .fundraiserEnded else
  if ¬ prior.getD 0 + amount < u64Limit then .error .mathOverflow else
  if ¬ f.current + amount < u64Limit then .error .mathOverflow else
  let opened := openedAfter f.openContributions prior
  if ¬ opened < u32Limit then .error .mathOverflow else
  -- The transfer from the contributor's ATA into the vault.
  match debit s contributor f.mint amount with
  | .error e => .error e
  | .ok s =>
  if ¬ f.vault + amount < u64Limit then .error .overflow else
  let f' := { f with current := f.current + amount, openContributions := opened }
  .ok (setContribution (setFundraiser s maker (some { f' with vault := f.vault + amount }))
    maker contributor (some (prior.getD 0 + amount)))

/-- `check_contributions()`, signed by `signer`, on the fundraiser at `maker`. The Rust takes
`mint_to_raise` without an `address = fundraiser.mint_to_raise` constraint; the model always uses
the fundraiser's mint (see the README). -/
def checkContributions (s : State) (signer maker : Wallet) : Except Failure State :=
  -- `fundraiser`: must exist, at the PDA of the signer.
  match s.fundraiser maker with
  | none => .error .accountNotInitialized
  | some f =>
  if signer ≠ maker then .error .constraintSeeds else
  -- `handle_check_contributions`
  if f.claimed then .error .fundraiserClaimed else
  if ¬ f.target ≤ f.current then .error .targetNotMet else
  -- `maker_ata` is `init_if_needed`. That cannot fail, so the model creates it here, just
  -- before the transfer of the whole vault into it.
  let s := createIfNeeded s maker f.mint
  match credit s maker f.mint f.vault with
  | .error e => .error e
  | .ok s => .ok (setFundraiser s maker (some { f with claimed := true, vault := 0 }))

/-- `refund()`, sent by anyone, for `contributor`'s contribution to the fundraiser at `maker`. -/
def refund (s : State) (contributor maker : Wallet) : Except Failure State :=
  -- `fundraiser`: must exist.
  match s.fundraiser maker with
  | none => .error .accountNotInitialized
  | some f =>
  -- `contribution`: must exist.
  match s.contribution maker contributor with
  | none => .error .accountNotInitialized
  | some a =>
  -- `contributor_ata`: an existing ATA. `vault` exists with the fundraiser.
  match s.ata contributor f.mint with
  | none => .error .accountNotInitialized
  | some _ =>
  -- `handle_refund`
  if ¬ f.duration ≤ elapsedDays s f then .error .fundraiserNotEnded else
  if ¬ f.current < f.target then .error .targetMet else
  if ¬ a ≤ f.current then .error .mathOverflow else
  if f.openContributions = 0 then .error .mathOverflow else
  -- The transfer from the vault to the contributor's ATA, then `close = contributor`.
  if ¬ a ≤ f.vault then .error .insufficientFunds else
  match credit s contributor f.mint a with
  | .error e => .error e
  | .ok s =>
    let f' := { f with current := f.current - a, openContributions := f.openContributions - 1 }
    .ok (setContribution (setFundraiser s maker (some { f' with vault := f.vault - a }))
      maker contributor none)

/-- `close_fundraiser()`, signed by `signer`, on the fundraiser at `maker`. -/
def closeFundraiser (s : State) (signer maker : Wallet) : Except Failure State :=
  -- `fundraiser`: must exist, at the PDA of the signer.
  match s.fundraiser maker with
  | none => .error .accountNotInitialized
  | some f =>
  if signer ≠ maker then .error .constraintSeeds else
  -- `handle_close_fundraiser`: the first three checks run only while unclaimed.
  if f.claimed = false ∧ ¬ f.duration ≤ elapsedDays s f then .error .fundraiserNotEnded else
  if f.claimed = false ∧ ¬ f.current < f.target then .error .targetMet else
  if f.claimed = false ∧ f.current ≠ 0 then .error .refundsOutstanding else
  if f.openContributions ≠ 0 then .error .contributionsOpen else
  -- `maker_ata` is `init_if_needed`, created here as in `checkContributions`. The whole vault
  -- goes to it (the Rust skips an empty vault; moving nothing changes nothing), then the vault
  -- and the fundraiser close.
  let s := createIfNeeded s maker f.mint
  match credit s maker f.mint f.vault with
  | .error e => .error e
  | .ok s => .ok (setFundraiser s maker none)

/-- `close_contribution()`, sent by anyone, for `contributor`'s contribution to the fundraiser
at `maker`. -/
def closeContribution (s : State) (contributor maker : Wallet) : Except Failure State :=
  -- `fundraiser`: must exist, with `constraint = fundraiser.claimed`.
  match s.fundraiser maker with
  | none => .error .accountNotInitialized
  | some f =>
  if f.claimed = false then .error .fundraiserNotClaimed else
  -- `contribution`: must exist.
  match s.contribution maker contributor with
  | none => .error .accountNotInitialized
  | some _ =>
  -- `handle_close_contribution`, then `close = contributor`.
  if f.openContributions = 0 then .error .mathOverflow else
  .ok (setContribution (setFundraiser s maker
    (some { f with openContributions := f.openContributions - 1 })) maker contributor none)

/-! ## What anyone can do outside the program -/

/-- A wallet sends tokens from its ATA to another wallet's ATA. -/
def transfer (s : State) (src dst : Wallet) (m : Mint) (amount : Nat) : Except Failure State :=
  if src = dst then .error .accountBorrowFailed else
  match debit s src m amount with
  | .error e => .error e
  | .ok s => credit s dst m amount

/-- A wallet sends tokens to a fundraiser's vault. A vault is an ordinary token account, so anyone
can send its mint to it. -/
def donate (s : State) (src maker : Wallet) (amount : Nat) : Except Failure State :=
  match s.fundraiser maker with
  | none => .error .accountNotInitialized
  | some f =>
  match debit s src f.mint amount with
  | .error e => .error e
  | .ok s =>
  if f.vault + amount < u64Limit then .ok (setFundraiser s maker (some { f with vault := f.vault + amount }))
  else .error .overflow

/-- Anyone can create a wallet's ATA for a mint. -/
def createAta (s : State) (w : Wallet) (m : Mint) : Except Failure State :=
  match s.ata w m with
  | none => .ok (setAta s w m (some 0))
  | some _ => .error .accountAlreadyInUse

/-- A wallet closes its own empty ATA. -/
def closeAta (s : State) (w : Wallet) (m : Mint) : Except Failure State :=
  match s.ata w m with
  | some 0 => .ok (setAta s w m none)
  | _ => .error .accountNotInitialized

/-- Time passes: the clock moves to `t`, which is never earlier than it was. -/
def tick (s : State) (t : Nat) : State := { s with now := t }

/-! ## Runs

`W` bounds the wallets a run uses, so that a mint's total supply is a finite sum: every theorem
holds for every `W`. -/

inductive Step (W : Nat) : State → State → Prop
  | initializeFundraiser {s s'} (maker mint amount duration) (hw : maker < W)
      (h : initializeFundraiser s maker mint amount duration = .ok s') : Step W s s'
  | contribute {s s'} (contributor maker amount) (hc : contributor < W)
      (h : contribute s contributor maker amount = .ok s') : Step W s s'
  | checkContributions {s s'} (signer maker) (h : checkContributions s signer maker = .ok s') :
      Step W s s'
  | refund {s s'} (contributor maker) (h : refund s contributor maker = .ok s') : Step W s s'
  | closeFundraiser {s s'} (signer maker) (h : closeFundraiser s signer maker = .ok s') :
      Step W s s'
  | closeContribution {s s'} (contributor maker) (h : closeContribution s contributor maker = .ok s') :
      Step W s s'
  | transfer {s s'} (src dst m amount) (hs : src < W) (hd : dst < W)
      (h : transfer s src dst m amount = .ok s') : Step W s s'
  | donate {s s'} (src maker amount) (hs : src < W) (h : donate s src maker amount = .ok s') :
      Step W s s'
  | createAta {s s'} (w m) (hw : w < W) (h : createAta s w m = .ok s') : Step W s s'
  | closeAta {s s'} (w m) (h : closeAta s w m = .ok s') : Step W s s'
  | tick {s} (t) (h : s.now ≤ t) : Step W s (tick s t)

inductive Reachable (W : Nat) (s₀ : State) : State → Prop
  | init : Reachable W s₀ s₀
  | step {s s'} : Reachable W s₀ s → Step W s s' → Reachable W s₀ s'

/-! ## Sums -/

def sumTo : Nat → (Nat → Nat) → Nat
  | 0, _ => 0
  | n + 1, f => sumTo n f + f n

def vaultOf (o : Option Fundraiser) (m : Mint) : Nat :=
  match o with
  | some f => if f.mint = m then f.vault else 0
  | none => 0

/-- Every token of mint `m` held in the ATAs of the first `W` wallets and the vaults of their
fundraisers. -/
def total (W : Nat) (s : State) (m : Mint) : Nat :=
  sumTo W (fun w => (s.ata w m).getD 0) + sumTo W (fun w => vaultOf (s.fundraiser w) m)

/-- 1 for an open contribution, 0 for none. -/
def isOpen (o : Option Nat) : Nat :=
  match o with
  | some _ => 1
  | none => 0

/-- How many of the first `W` wallets have an open contribution to the fundraiser at `maker`. -/
def openCount (W : Nat) (s : State) (maker : Wallet) : Nat :=
  sumTo W (fun c => isOpen (s.contribution maker c))

/-- The stored amounts of the first `W` wallets' contributions to the fundraiser at `maker`. -/
def contributed (W : Nat) (s : State) (maker : Wallet) : Nat :=
  sumTo W (fun c => (s.contribution maker c).getD 0)

end Fundraiser
