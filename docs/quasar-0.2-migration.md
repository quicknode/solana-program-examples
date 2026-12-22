# Migrating a Quasar example from 0.1.0 to 0.2.0

The Quasar examples moved from the `0.1.0-release` branch (rev `be60fca`) to the
`0.2.0-release` branch (rev `1515a67`). 0.2.0 is a rewrite of Quasar ("typed core"), so
most programs and every test change. Neither version is on crates.io: both are pinned by
git rev.

Why: Quasar 0.1.0 runs `cargo build-sbf --tools-version v1.52` with no `--arch`. Solana
CLI 4.x builds SBPFv3 by default and platform tools v1.52 cannot, so every 0.1.0 build
fails on 4.x. Its IDL build also links with `-L dependency=<dir>/deps`, which Rust 1.100's
new build-dir layout no longer creates. 0.2.0 builds with platform tools v1.57 and
`--arch v3`, and builds the IDL with `cargo test`.

Toolchain: Solana CLI 4.3.2, Rust 1.99.1 or newer (the Agave 4.5 crates under Mollusk need
at least 1.99.1; 1.100 works too), and `quasar-cli` from the same rev:

```bash
cargo install --git https://github.com/blueshift-gg/quasar --rev 1515a67 quasar-cli --locked
```

Upstream references at that rev: `README.md`, `ARCHITECTURE.md`, `examples/` (vault,
lamport-vault, escrow, multisig, amm), `tests/features/src/lib.rs` (every wrapper,
constraint and effect once), `metadata/README.md` (Metaplex, with its own migration
notes), `spl/src/token.rs`, `lang/src/cpi.rs`, `test/src/lib.rs`.

## Project files

### `Cargo.toml`

Seed a new crate's `Cargo.lock` from upstream's at the same rev, then let cargo trim it:
`git show 1515a67:Cargo.lock > Cargo.lock && cargo metadata --format-version 1 >/dev/null`
from a clone of Quasar. A fresh resolve (`cargo generate-lockfile` or `cargo update`) can
pick a `solana-system-interface` built on another `solana-instruction` than Mollusk's, and
the test build then fails in `solana-loader-v3-interface` with E0308.

```toml
[package]
edition = "2024"

[lib]
# "cdylib" is the deployable program; "lib" lets the IDL build and the tests
# link the crate on the host.
crate-type = ["cdylib", "lib"]

[features]
no-entrypoint = []
debug = ["quasar-lang/debug"]

[dependencies]
quasar-lang = { git = "https://github.com/blueshift-gg/quasar", rev = "1515a67" }
# only if the program uses SPL Token:
quasar-spl = { git = "https://github.com/blueshift-gg/quasar", rev = "1515a67" }
# only if the program uses Metaplex:
quasar-metadata = { git = "https://github.com/blueshift-gg/quasar", rev = "1515a67" }

[dev-dependencies]
quasar-test = { git = "https://github.com/blueshift-gg/quasar", rev = "1515a67" }
```

- Remove the `zeropod = "=0.3.3"` pin and its comment: 0.2.0 uses zeropod 0.4.
- Remove `solana-instruction` from `[dependencies]` unless the program's own code uses it.
- Remove the `alloc`, `client` and `idl-build` features: 0.2.0 does not use them.
- Test-only crates, when the tests need them (exact pins, as upstream uses):
  - token state: `spl-token-interface = "=2.0.0"`, `solana-program-pack = "=3.1.0"`,
    `solana-program-option = "=3.0.0"`
  - Token-2022 and the Associated Token Account program ELFs:
    `mollusk-svm-programs-token = "=0.17.1-agave-4.5.0-rc.1"` (`token2022::ELF`,
    `associated_token::ELF`). Pin it exactly: crates.io also has a plain 0.17.1, which
    cargo would otherwise prefer.
- Replace `Cargo.lock` with one seeded from upstream's (above), not a fresh
  `cargo generate-lockfile`, and commit it.

### `Quasar.toml`

```toml
[project]
name = "<same name as before>"

[toolchain]
type = "solana"

[testing]
language = "rust"

[testing.rust]
framework = "mollusk"

[testing.rust.test]
program = "cargo"
args = ["test"]

[clients]
path = "target/client"
languages = ["rust"]
```

`[clients] targets` is now `languages`, and `[testing] command` is now
`[testing.rust.test]`.

## Program code

| 0.1.0 | 0.2.0 |
|---|---|
| `#![cfg_attr(not(test), no_std)]` + `mod tests;` | `#![no_std]`; tests move to `tests/*.rs` |
| `#[instruction(discriminator = 3)]` | `#[instruction(3)]` (same byte on the wire) |
| `#[instruction(discriminator = [a, b, ..])]` (8-byte, as transfer hooks use) | `#[instruction([a, b, ..])]`; every handler in a program must use the same width |
| `pub fn f(ctx: Ctx<A>, amount: u64, bump: u8)` | `#[derive(InstructionData)] pub struct FArgs { pub amount: u64, pub bump: u8 }` and `pub fn f(mut ctx: Ctx<A, FArgs>)`, reading `ctx.data.amount` |
| `-> Result<(), ProgramError>` | `-> Result<()>` (the prelude's alias) |
| `#[account(discriminator = 1, set_inner)]` | `#[account(discriminator = 1)]`; `set_inner` always exists |
| `x.set_inner(XInner { .. })` | `x.set_inner(&X { .. })?` |
| `PodU64` / `PodU32` / `PodBool` fields, `.into()`, `PodU64::from(n)` | plain `u64` / `u32` / `bool` fields; read `x.field()`, write `x.set_field(v)?` (setters return a zeropod error: `x.set_field(v)?; Ok(())`, not `return x.set_field(v)`) |
| `String<N>` / `Vec<T, N>` in account data | `#[max_len(N)] pub s: String`, `#[max_len(N)] pub v: Vec<T>`; setters `set_s(&str)?`, `set_v(&[T])?`. **Layout change:** the length prefix is always a `u32` (0.1.0 used `u8`, or `u16`), and fields sit in Borsh order (0.1.0's compact header of lengths is gone) |
| `String<N>` / `Vec<T, N>` in instruction data | `quasar_lang::zeropod::ArrayString<N>` / `ArrayVec<T, N>` with a **literal** `N` (a `String` there is a compile error). **Wire change:** instruction data is always the full size (`u32` length plus `N` bytes of room), so a large `N` can push a transaction past the 1,232-byte limit of legacy and v0 transactions: send it as a v1 transaction |
| `#[seeds(b"x", a: Address)]` on an account + `address = X::seeds(a.address())` | same `#[seeds(..)]`; the field is `Pda<Account<X>>` with `seeds(a)` |
| a PDA that is not one of the program's accounts | `#[derive(Seeds)] #[seeds(b"vault", user: Address)] pub struct VaultPda;` and `Pda<UncheckedAccount, VaultPda>` |
| `init, payer = p, address = ..` | `init(payer = p), seeds(..)`; `init(payer = p, idempotent)` for init-if-needed. A PDA whose seeds are all literals needs `seeds()` with `init` (bare `seeds` only works for checks). A non-idempotent `init` of an existing account fails in the System Program with `AccountAlreadyInUse` (`Custom(0)`) |
| a stored bump, signing | `VaultPda::seeds(&key).with_bump(vault.bump())`, or `account.signer()` for a `Pda<Account<..>>` |
| `has_one = x`, `constraint = expr @ E` | `has_one(x)`, `has_one(x @ E)`, `check(expr @ E)` |
| `close = to` | `close(to = to)` |
| `realloc = ..` | `realloc(payer = p)` on a variable-length kind; the setters grow it |
| `#[error_code] enum E { A = 6000, B }` | `#[error_code] enum E { #[msg("..")] A, B }`: variants are numbered from 6000 and take no `= n`. An enum whose codes did not start at 6000, or had gaps, needs leading placeholder variants (matching the Anchor enum) or `ProgramError::Custom(n)` constants to keep its codes |
| `Sysvar<Clock>` / `Rent::get()?` | `Clock::get()?` and `Rent::get()?` still work (`SysvarData` is in the prelude); `Sysvar<Clock>` / `Sysvar<Rent>` accounts also exist. In tests, change the clock by rewriting the harness's Clock account (`keyed_account_for_clock_sysvar()`): `runtime().sysvars` alone does not reach `Clock::get()` |
| framework error codes | `HasOneMismatch` (3005) is now `Error::HasOne` (3004); `InvalidPda` (3002) is now `ProgramError::InvalidSeeds`. Note each change in the example's CHANGELOG |
| debiting lamports directly | `sub_lamports` exists on `UncheckedAccount` and `Account<K>` only, not on `Signer` |
| `Program<P>` | checks only that the account is executable; calls always go to `P::ID`. `Interface<I>` checks the key |
| remaining accounts | `pub rest: Remaining<UncheckedAccount>` (or `Remaining<Signer>`), iterated with `for a in &mut ctx.accounts.rest { let a = a?; .. }` |
| `.to_account_view().address()` | `.address()` |
| `unsafe` `AccountView` casts on an `UncheckedAccount` | `data()`, `data_mut()`, `resize(len)`, `sub_lamports(n)` and `Wrapper::add_lamports(n)`; a manual close is `sub_lamports` + `add_lamports` + `data_mut().fill(0)` |
| `try_find_program_address` + `Seed::from` | `quasar_lang::pda::Seeds::new([b"x".as_slice(), key.as_ref()]).canonical(&ID)` returns `(address, bump)`; `.with_bump(b)` gives signer seeds |
| `address!("..")`, `Pubkey::from_str_const` | `Address::from_str_const("..")` |
| `log!` / `msg!` | the prelude has no text log: depend on `solana-msg = { version = "3.1.0", default-features = false }` and call `solana_msg::sol_log("..")` |
| `[u8; MAX_NAME]` in instruction data | literal lengths only (`[u8; 32]`): the IDL build rejects a named constant; guard with `const _: () = assert!(MAX_NAME == 32);` |
| `system_program.transfer(&from, &to, n)` | `system_program.transfer(&mut from, &mut to, n).invoke()?` |
| `system_program.create_account(&payer, &new, lamports, space, owner)` | `quasar_lang::system::create(&system_program, &payer, &mut new, space, &owner, None::<&SignerSeeds<'_, 0>>, &RentSource::new(None))?`: it computes the rent itself, and pass `Some(&seeds)` for a PDA. Prefer `#[account(init(payer = ..))]` when the account is one of the program's kinds |
| events | `#[event(discriminator = n)] struct E { .. }` and `emit!(E { .. })` |

`#[program]` now generates a module per instruction, named after the handler
(`crate::increment`, holding `instruction(..)` for clients and tests). A
`pub use instructions::*;` at the crate root that re-exports modules of the same names is
ambiguous: re-export the account structs by name instead.

The `quasar build` lints (P001 version field, P002 reserved padding, P006 no signer, L001
disconnected accounts) are warnings. Do not change an example's account layout to silence
them.

### SPL Token (`quasar-spl`)

> **Watch out:** `has_one(owner)` on an account whose stored field is named `owner`
> expands to `account.owner()`, which is the wrapper's method: it compares the program
> that owns the account, not the stored field. The same goes for fields named `address`,
> `lamports` or `data`. Write `check(PositionView::owner(&position) == owner.address() @
> Error::HasOne)` instead.

> **Watch out:** on an `InterfaceAccount<TokenAccount>`, `x.owner()` calls the wrapper's
> method and returns the program that owns the account (the Token program), not the token
> account's `owner` field. It compiles without a warning. Write `(*x).owner()` for the
> field.

```rust
use quasar_spl::prelude::*; // token, Mint, TokenAccount, Token, Token2022, TokenInterface

pub mint: InterfaceAccount<Mint>,
pub from: InterfaceAccount<TokenAccount>,
pub token_program: Program<Token>,            // classic only
pub token_program: Interface<TokenInterface>, // Token or Token-2022

token::transfer(&token_program, &mut from, &mut to, &authority, amount).invoke()?;
token::mint_to(&token_program, &mut mint, &mut to, &authority, amount).invoke_signed(&signer)?;
token::burn(&token_program, &mut from, &mut mint, &authority, amount).invoke()?;
token::close_account(&token_program, account, &mut destination, &authority).invoke()?;
```

- Use `InterfaceAccount<Mint>` and `InterfaceAccount<TokenAccount>` even for classic-only
  programs. `Account<Mint>` and `Account<TokenAccount>` compile, but 0.2.0's IDL build
  cannot describe their `COption` fields and `quasar build` fails. `Program<Token>` still
  limits the calls to classic SPL Token, which refuses Token-2022 accounts.
- Creating mints and token accounts: `#[account(init(payer = p), mint(decimals = 6,
  authority = pool))]` and `#[account(init(payer = p), token(mint = m, authority = a))]`.
  Checking existing ones: `token(mint = .., authority = ..)` without `init`.
- 0.2.0 has no helpers for `approve`, `revoke`, `transfer_checked`, `sync_native`,
  `initialize_mint`, `initialize_account`, the Associated Token Account program or
  Token-2022 extensions. Build those calls by hand (below), with the instruction layouts
  from the SPL sources.
- No Associated Token Account support: build its `CreateIdempotent` (tag 1) by hand. When
  the payer is also the wallet, passing it twice needs `unsafe CpiAccount::paying`, which
  is within its contract here because the call only takes the payer's lamports.
- `init` with `token(..)` takes no `seeds`, so a token account at a PDA is
  `Pda<UncheckedAccount, XPda>`, created with `system::create(.., Some(&seeds), ..)` and a
  hand-built `InitializeAccount3` (tag 18).
- A hand-built call that writes a token account leaves its wrapper unusable until
  `x.reload()?`, and that includes passing it to `close_account` afterwards: skipping the
  reload there is an access violation. `token::close_account` consumes the account, so take `ctx.accounts` by
  value in that handler.
- `initialize_mint2` exists in `quasar_spl::token` but is private: only the `mint(..)`
  constraint calls it. A mint that needs extension instructions before it is initialized,
  or one created by hand at a PDA, gets its `InitializeMint2` (tag 20) built by hand.
- To sign for a PDA the program does not own (a mint or token account at a PDA), declare
  it `#[account(seeds())] pub mint: Pda<InterfaceAccount<Mint>, MintPda>` (or
  `Pda<UncheckedAccount, MintPda>` before it exists) and sign with
  `MintPda::seeds().with_bump(accounts.mint.bump())`.
- One account in two roles of one call, such as a mint that is its own mint authority:
  0.2.0 has no safe way to pass it. `CpiAccount::writable` needs the only `&mut` borrow,
  and `CpiAccount::paying` is `unsafe` and only covers calls that change lamports alone,
  so it does not cover `MintTo`, which changes the mint's data. Do not use `paying` there.
  The workaround is to split the roles across two accounts: `tokens/pda-mint-authority`
  makes a second PDA, `["mint_authority"]`, the mint's authority, so `token::mint_to`
  works with no `unsafe`. This is a breaking change for clients (one more account) and for
  existing mints, so say so in the CHANGELOG. When the call changes only the account's
  lamports (a payer that is also the wallet, or the destination of a close that also
  signs), `paying` is within its contract: see `finance/options` and `finance/lending`.
  Quasar needs a safe way to pass one account in two roles; until it has one, this split
  is the only safe form.

`system::create` succeeds on an address that already holds lamports (it tops it up, then
allocates and assigns, as Anchor does). A raw `CreateAccount` in 0.1.0 failed there, though
0.1.0's `init` already handled it. Mention the change in the example's CHANGELOG when the
0.1.0 program created accounts with a raw call.

### Calls to any other program

The prelude does not export these: import them.

```rust
use quasar_lang::{
    cpi::{Cpi, CpiAccount},
    pda::SignerSeeds,
    sysvar::RentSource,
    wrapper::ProgramId,
};

// Token-2022 itself is `quasar_spl::prelude::Token2022`: `Program<Token2022>`.
// Any other program gets a marker type:
pub struct NoopProgram;
impl ProgramId for NoopProgram {
    const ID: Address = Address::from_str_const("noopb9bkMVfRPU8AsbpTUg8AQkHtKwMYZiFUjNRtMmV");
}

pub token_program: Program<Token2022>,

// InitializeNonTransferableMint (Token-2022 instruction 32), no data after the tag.
Cpi::new(
    &accounts.token_program,
    [CpiAccount::writable(&mut accounts.mint)],
    [32u8],
)
.invoke()?;
```

- `CpiAccount::readonly(&a)`, `CpiAccount::writable(&mut a)`, `.signer()` for a signer or
  for the PDA that signs with `invoke_signed(&seeds)`.
- An account passed writable to a call that does not promise to keep it is unusable
  afterwards until `account.reload()?` checks it again. Reading it without `reload()`
  ends the program.
- Variable-length data: build a buffer of the maximum size and call
  `.with_data_len(len)?` before `invoke`.
- The account count of a `Cpi` is fixed at compile time. A call with a variable number of
  accounts, such as a Merkle proof, needs one call per count (see
  `compression/cnft-burn/quasar/src/proof.rs`).
- Syscalls that 0.2.0 does not wrap (its `syscalls` module is private): use the Solana
  crates, such as `solana-keccak-hasher` and `solana-secp256k1-recover`. A hand-declared
  `extern "C"` syscall does not link on SBPFv3.
- `mint(..)` cannot set a freeze authority, and `init` steps run before the handler, so a
  token account for a mint the handler creates must also be created by hand.
- An `init` field always loads as a `Signer`, even with `idempotent`, and the IDL and
  generated client mark it signer: a client must sign for a token account even when it
  already exists. Note this in the CHANGELOG as a client-visible change.
- Sysvars: every Solana sysvar is built in, in `quasar_lang::sysvar` (`Clock`, `Rent`,
  `EpochSchedule`, `EpochRewards`, `LastRestartSlot`, `SlotHashes`, `StakeHistory`,
  `Instructions`), as a `Sysvar<..>` account or through `get()` (for fixed-size sysvars,
  from the `FixedSysvar` trait in the prelude). `SysvarData` is sealed, so
  a program cannot define its own sysvar type. (At rev `5d6adbb`, before the built-ins,
  some ports here defined `LastRestartSlot` themselves; rev `1515a67` replaced those.)
- Constraints can read instruction data through `#[data(T)]`, so seeds and addresses can
  use instruction arguments.
- `quasar-metadata`: `init_metadata` and `init_master_edition` take the `UncheckedAccount`
  by value, so destructure `ctx.accounts`. `create_metadata_accounts_v3` cannot encode
  creators, a collection or collection details: build that call by hand when you need them.
- Duplicate accounts: 0.2.0 rejects any account that appears twice in one instruction,
  in declared fields or in `Remaining`, with `DuplicateAccount` (`0xbb8`). 0.1.0's
  `#[account(dup)]` has no equivalent. An optional field (`Option<UncheckedAccount>`, sent
  as the program ID when absent) can stand in for "same as another account".

## Tests

Tests move from `src/tests.rs` (`#[quasar_test]`, `test.send(XInstruction { .. })`) to
integration tests in `tests/<name>.rs` on the 0.2.0 harness, which runs the built
`target/deploy/<name>.so` under Mollusk:

```rust
use my_program::{Amount, ID};
use quasar_lang::Address;
use quasar_test::Test;

const SYSTEM: Address = Address::new_from_array([0; 32]);

#[test]
fn a_deposit_is_recorded() {
    let mut t = Test::new(ID, "my_program");          // the .so's name, underscores
    let user = t.wallet(10_000_000_000);              // or t.set(KEY, SYSTEM, lamports, vec![])
    let vault = t.set(vault_of(&user), SYSTEM, 0, vec![]); // an account `init` will create
    t.run(my_program::deposit::instruction((user, vault, SYSTEM), Amount { amount: 1 }))
        .succeeds();
    assert_eq!(t.read::<Vault>(&vault).amount, 1);
}
```

- `ProgramError::Runtime("IllegalOwner")` style assertions become `ProgramError::IllegalOwner`.
  An account that "does not exist" in 0.1.0 tests is an empty system account in 0.2.0
  (`t.set(key, SYSTEM, 0, vec![])` overwrites, so check `t.state()` first when a helper may
  run twice). Raw instructions for other programs: `quasar_lang::client::{Instruction,
  AccountMeta}`.
- Every account an instruction names must exist in the test, including PDAs that `init`
  will create: add them as empty system accounts with `t.set(key, SYSTEM, 0, vec![])`.
- `instruction(accounts, data)`: `accounts` is a tuple of addresses in field order, or a
  bare `Address` for one account; `data` is the `InstructionData` struct, or `()`.
  `Remaining` accounts: a trailing `Vec<Address>` in the tuple (read-only), or push
  `AccountMeta`s onto the returned instruction's `accounts`. An `Option<W>` field takes
  `Option<Address>`.
- Program-owned state: `t.account_at(key, &Kind { .. })` writes it, `t.read::<Kind>(&key)`
  reads it. Raw: `t.set`, `t.data`, `t.lamports`, `t.owner`.
- Outcomes: `.succeeds()`, `.fails(ProgramError::X)` or `.fails(MyError::X)`,
  `.rejected(InstructionError::..)`, `.logs()`, `.events()`, `.return_data()`.
- Classic SPL Token: `t.add_elf(Token::ID, Test::spl_token_elf())`. Token-2022 and the
  Associated Token Account program: `mollusk_svm_programs_token::token2022::ELF` and
  `::associated_token::ELF`.
- Token state: pack `spl_token_interface::state::{Mint, Account}` with
  `solana_program_pack::Pack::pack_into_slice` and `t.set(key, Token::ID, t.rent(LEN),
  data)`; read balances back with `Account::unpack(t.data(&key))`. See upstream
  `examples/escrow/tests/escrow.rs`.
- Other programs (Metaplex, Bubblegum, Account Compression, noop): load the fixture that
  the Anchor copy already has, for example
  `t.add_elf(id, &std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../anchor/tests/fixtures/mpl_token_metadata.so")).unwrap())`.
- Keep every test the 0.1.0 suite had, with the same assertions. A test that cannot be
  expressed on the 0.2.0 harness is a finding to report, not one to drop.
- CI runs `cargo clippy -- -D warnings` in each crate, which checks the program but not
  `tests/`. Run `cargo clippy --all-targets` locally to lint the tests as well.

### Framework error codes

Tests that assert a framework error change:

| 0.1.0 | 0.2.0 |
|---|---|
| `HasOneMismatch` (3005) | `HasOne` (3004) |
| `ConstraintViolation` (3004) | `Constraint` (3005) |
| `AddressMismatch` (3012) | `Address` (3006) |
| `AccountBorrowFailed` for a duplicate account | `DuplicateAccount` (3000) |
| `IllegalOwner` for an empty system account in an `Account<K>` field | `DataLength` (3002): length is checked before owner |
| `InvalidAccountData` for a `token(authority = ..)` mismatch | `token::Error::Authority` (3101) |
| wrong PDA | `ProgramError::InvalidSeeds` |

## Other differences

- Array lengths must be literals in account fields as well as instruction data. Use the
  literal plus `const _: () = assert!(MAX == 200);`.
- `seeds(..)` can name the account's own stored fields, such as
  `seeds(bet.outcome(), bettor, bump = bet.bump())`. Constraints run in the order written.
- `use instructions::*;` in `lib.rs` hides the generated `<ix>::instruction` client
  modules from the tests: import the accounts structs by name.
- Test harness details: `Test` already has an `account<K>()` method, so a helper trait
  cannot reuse that name. `Test::read::<K>` returns plain fields (no `u64::from(..)`).
  `Outcome` has `is_ok()` but no `is_err()`. Mollusk reads `Clock` and `LastRestartSlot`
  from accounts set with `t.set(..)`.
- `Token::ID` needs `use quasar_lang::wrapper::ProgramId`. `quasar_lang::pda::find` is a
  `const fn`, so tests can keep PDA addresses in constants.
- `require_keys_eq!` is gone: use `require!(a == b, Error)`. An error enum's `as u32` no
  longer includes the 6000 base, so tests compare with `MyError::X.into()`.
- `Remaining<T>` holds one account type and can be iterated once. The generated client
  marks every remaining account read-only (or every one writable, with `mut`), so a client
  that needs a mix sets each `is_writable` itself. `quasar build`'s P007 lint suggests
  `Remaining<T, N>`, which does not exist in 0.2.0.
- A program whose address is stored in an account rather than known at compile time needs
  its own `Callee` wrapper (see `finance/managed-fund/quasar/managed-fund/src/router.rs`).
  Check the passed key against the stored address before calling it.
- Tests that warp the clock: the Clock account stored with `t.set(..)` overrides the
  runtime's, so store it again after a warp. Mollusk's `warp_to_slot` resets
  `unix_timestamp` to 0. 0.1.0's `quasar-svm` has no 0.2.0 counterpart; Mollusk's
  `Sysvars` covers the clock tests (see `finance/lending/quasar/tests/lending.rs`).
