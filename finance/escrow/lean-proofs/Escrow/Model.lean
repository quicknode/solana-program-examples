/-!
# A model of the escrow program

A hand-written Lean model of the Anchor v2 program in `../anchor/programs/escrow/src/`. Each
handler follows the Rust statement by statement: first the checks the account constraints make,
in the order of the fields in the `*AccountConstraints` struct, then the handler body.

Token accounts are modelled by their balances. A wallet's associated token account (ATA) for a
mint is `State.ata wallet mint`: `none` if it does not exist, `some balance` if it does. The
program only uses ATAs, so other token accounts a wallet may hold are not modelled. An offer is
`State.offer maker id`, at the PDA with seeds `"offer"`, the maker and the id; its vault's
token-A balance is stored in the offer.
-/

namespace Escrow

/-- A token account's balance is a `u64`. -/
def u64Limit : Nat := 2 ^ 64

/-- Why an instruction fails. -/
inductive Failure
  /-- `EscrowError::ZeroAmount` -/
  | zeroAmount
  /-- `EscrowError::OfferTermsChanged` -/
  | offerTermsChanged
  /-- One mutable account loaded into two slots of the same instruction. -/
  | accountBorrowFailed
  /-- `address = offer.maker` does not hold: the signer is not the offer's maker. -/
  | constraintAddress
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

/-- An open offer, with its vault's balance. -/
structure Offer where
  mintA : Mint
  mintB : Mint
  /-- `Offer.token_b_wanted_amount` -/
  wanted : Nat
  /-- The vault's token-A balance. -/
  vault : Nat
  /-- How much token A `make_offer` moved into the vault. The program does not store this; the
  model keeps it so theorems can compare the vault with it. -/
  deposited : Nat
  deriving DecidableEq, Repr

structure State where
  ata : Wallet → Mint → Option Nat
  offer : Wallet → Nat → Option Offer

/-! ## Updates -/

def setAta (s : State) (w : Wallet) (m : Mint) (v : Option Nat) : State :=
  { s with ata := fun w' m' => if w' = w ∧ m' = m then v else s.ata w' m' }

def setOffer (s : State) (w : Wallet) (i : Nat) (o : Option Offer) : State :=
  { s with offer := fun w' i' => if w' = w ∧ i' = i then o else s.offer w' i' }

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

/-- `make_offer(id, token_a_offered_amount, token_b_wanted_amount)`, signed by `maker`. -/
def makeOffer (s : State) (maker : Wallet) (id : Nat) (mintA mintB : Mint)
    (amount wanted : Nat) : Except Failure State :=
  -- `maker_token_account_a` and `maker_token_account_b` are the same account when the mints are.
  if mintA = mintB then .error .accountBorrowFailed else
  -- `maker_token_account_a`: an existing ATA.
  match s.ata maker mintA with
  | none => .error .accountNotInitialized
  | some _ =>
  -- `maker_token_account_b`: `init_if_needed`.
  let s := createIfNeeded s maker mintB
  -- `offer`: `init`.
  match s.offer maker id with
  | some _ => .error .accountAlreadyInUse
  | none =>
  -- `handle_validate_offer`
  if ¬ (0 < amount ∧ 0 < wanted) then .error .zeroAmount else
  -- `handle_send_offered_tokens_to_vault`: the vault, created empty by `init_if_needed` (see the
  -- README), receives `amount`.
  match debit s maker mintA amount with
  | .error e => .error e
  | .ok s =>
  if ¬ amount < u64Limit then .error .overflow else
  -- `handle_save_offer`
  .ok (setOffer s maker id (some { mintA, mintB, wanted, vault := amount, deposited := amount }))

/-- `take_offer(minimum_token_a_out, maximum_token_b_in)`, signed by `taker`, for the offer at
`maker` and `id`. -/
def takeOffer (s : State) (taker maker : Wallet) (id : Nat) (minimumOut maximumIn : Nat) :
    Except Failure State :=
  -- `offer`: must exist; `maker`'s address is the offer's maker by the PDA seeds.
  match s.offer maker id with
  | none => .error .accountNotInitialized
  | some o =>
  -- `taker` and `maker` are both mutable, so the same wallet cannot fill both.
  if taker = maker then .error .accountBorrowFailed else
  -- `taker_token_account_a`: `init_if_needed`.
  let s := createIfNeeded s taker o.mintA
  -- `taker_token_account_b` and `maker_token_account_b`: existing ATAs.
  match s.ata taker o.mintB, s.ata maker o.mintB with
  | none, _ => .error .accountNotInitialized
  | some _, none => .error .accountNotInitialized
  | some _, some _ =>
  -- `handle_check_offer_terms`
  if ¬ (minimumOut ≤ o.vault ∧ o.wanted ≤ maximumIn) then .error .offerTermsChanged else
  -- `handle_send_wanted_tokens_to_maker`
  match debit s taker o.mintB o.wanted with
  | .error e => .error e
  | .ok s =>
  match credit s maker o.mintB o.wanted with
  | .error e => .error e
  | .ok s =>
  -- `handle_withdraw_and_close_vault`: the whole vault goes to the taker, then the vault and
  -- (by `close = maker`) the offer account close.
  match credit s taker o.mintA o.vault with
  | .error e => .error e
  | .ok s => .ok (setOffer s maker id none)

/-- `cancel_offer()`, signed by `signer`, for the offer at `maker` and `id`. -/
def cancelOffer (s : State) (signer maker : Wallet) (id : Nat) : Except Failure State :=
  match s.offer maker id with
  | none => .error .accountNotInitialized
  | some o =>
  -- `maker`: `address = offer.maker`.
  if signer ≠ maker then .error .constraintAddress else
  -- `maker_token_account_a`: an existing ATA.
  match s.ata maker o.mintA with
  | none => .error .accountNotInitialized
  | some _ =>
  -- `handle_cancel_offer`: the whole vault back to the maker, then both accounts close.
  match credit s maker o.mintA o.vault with
  | .error e => .error e
  | .ok s => .ok (setOffer s maker id none)

/-! ## What anyone can do outside the program -/

/-- A wallet sends tokens from its ATA to another wallet's ATA. -/
def transfer (s : State) (src dst : Wallet) (m : Mint) (amount : Nat) : Except Failure State :=
  if src = dst then .error .accountBorrowFailed else
  match debit s src m amount with
  | .error e => .error e
  | .ok s => credit s dst m amount

/-- A wallet sends tokens to an offer's vault. A vault is an ordinary token account, so anyone
can send its mint to it. -/
def donate (s : State) (src maker : Wallet) (id : Nat) (amount : Nat) : Except Failure State :=
  match s.offer maker id with
  | none => .error .accountNotInitialized
  | some o =>
  match debit s src o.mintA amount with
  | .error e => .error e
  | .ok s =>
  if o.vault + amount < u64Limit then .ok (setOffer s maker id (some { o with vault := o.vault + amount }))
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

/-! ## Runs

`W` and `I` bound the wallets and offer ids a run uses, so that a mint's total supply is a finite
sum: every theorem holds for every `W` and `I`. -/

inductive Step (W I : Nat) : State → State → Prop
  | make {s s'} (maker id mintA mintB amount wanted) (hw : maker < W) (hi : id < I)
      (h : makeOffer s maker id mintA mintB amount wanted = .ok s') : Step W I s s'
  | take {s s'} (taker maker id minimumOut maximumIn) (ht : taker < W) (hw : maker < W)
      (h : takeOffer s taker maker id minimumOut maximumIn = .ok s') : Step W I s s'
  | cancel {s s'} (signer maker id) (h : cancelOffer s signer maker id = .ok s') : Step W I s s'
  | transfer {s s'} (src dst m amount) (hs : src < W) (hd : dst < W)
      (h : transfer s src dst m amount = .ok s') : Step W I s s'
  | donate {s s'} (src maker id amount) (hs : src < W)
      (h : donate s src maker id amount = .ok s') : Step W I s s'
  | createAta {s s'} (w m) (hw : w < W) (h : createAta s w m = .ok s') : Step W I s s'
  | closeAta {s s'} (w m) (h : closeAta s w m = .ok s') : Step W I s s'

inductive Reachable (W I : Nat) (s₀ : State) : State → Prop
  | init : Reachable W I s₀ s₀
  | step {s s'} : Reachable W I s₀ s → Step W I s s' → Reachable W I s₀ s'

/-! ## A mint's total supply -/

def sumTo : Nat → (Nat → Nat) → Nat
  | 0, _ => 0
  | n + 1, f => sumTo n f + f n

def vaultOf (o : Option Offer) (m : Mint) : Nat :=
  match o with
  | some o => if o.mintA = m then o.vault else 0
  | none => 0

/-- Every token of mint `m` held in the ATAs of the first `W` wallets and the vaults of their
first `I` offers. -/
def total (W I : Nat) (s : State) (m : Mint) : Nat :=
  sumTo W (fun w => (s.ata w m).getD 0) + sumTo W (fun w => sumTo I (fun i => vaultOf (s.offer w i) m))

end Escrow
