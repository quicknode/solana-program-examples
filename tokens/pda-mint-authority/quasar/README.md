# PDA Mint Authority (Quasar)

Mint with a PDA as mint authority, so only the program can mint. The program lets any wallet mint any amount: see [Who can mint](../README.md#who-can-mint).

Only the program's upgrade authority can create the token, because the creator chooses its decimals for good: see [Who can create the token](../README.md#who-can-create-the-token). `create_mint` takes the program's `ProgramData` account as its second account, after `payer`, and fails with `NotUpgradeAuthority` for any other payer.

See also: [Pda Mint Authority overview](../README.md) and the [repository catalog](../../../README.md).

## Major concepts

- PDA mint authority, a separate PDA from the mint (see below)
- mint_to CPI, signed by the authority PDA
- Reading the upgrade authority from the program's `ProgramData` account
- `create_mint` takes a `decimals` instruction argument and initializes the mint with it
- `mint_tokens` takes `amount` in minor units, the raw integer the token program operates on

## Setup

From `tokens/pda-mint-authority/quasar/`:

```bash
quasar build
```

Prerequisites: [Quasar](https://quasar-lang.com/docs) CLI and [Agave](https://docs.anza.xyz/) toolchain (see `Quasar.toml`).

## Testing

Tests in `tests/` run the built program under [Mollusk](https://github.com/anza-xyz/mollusk) through `quasar-test`, with classic SPL Token (`Test::spl_token_elf()`) loaded alongside it. Build first, so the tests find `target/deploy/`:

```bash
quasar build
quasar test
```

Tests send instructions to the program and assert onchain state. No local validator.

## Why a separate mint authority

The [Anchor](../anchor/) and [Anchor v1](../anchor-v1/) versions use one PDA, `["mint"]`, as both
the mint's address and its mint authority. This version uses two PDAs: the mint at `["mint"]`,
and its mint authority at `["mint_authority"]`. Both versions show the same thing: only the
program can sign for the authority, so only the program can mint.

The reason is a limitation of Quasar 0.2.0. SPL Token's `MintTo` takes the mint (writable,
because its supply changes) and the mint authority (signing). When the mint is its own
authority, the program passes the same account in both positions. Quasar 0.2.0 has no safe
way to do that:

- `token::mint_to` takes the mint as `&mut` and the authority as `&`. Rust will not hand out
  both borrows of one account at once.
- `CpiAccount::writable` needs the only `&mut` borrow of the account, so a hand-built call
  hits the same conflict.
- The one way around the borrow, `unsafe { CpiAccount::paying(..) }`, documents that the call
  may change only the account's lamports. `MintTo` changes the mint's data, so using it here
  would break that contract. Breaking an `unsafe` contract is not safe even when the tests
  pass: Quasar may rely on the promise, and code added after the call would read a stale mint
  without any error.
- Quasar 0.1.0's `#[account(dup)]` has no 0.2.0 equivalent, and 0.2.0 refuses an instruction
  that names one account twice.

A separate authority PDA avoids the problem: the mint and its authority are different
accounts, and `token::mint_to` works with no `unsafe`. The cost is one more account in both
instructions.

### What Quasar would need

To express "the mint is its own authority" safely, Quasar needs a way to pass one account in
two roles of one call, for example a safe `CpiAccount` constructor that takes the account
once and fills two positions (writable in one, signing in the other), and reloads it after
the call like `writable` does. Until Quasar has that, a program whose PDA is both a mint and
its authority (or any account that a call both changes and signs with) needs the separate
authority this example uses.

## Usage

Read `src/` and `Quasar.toml`. Compare with the [Anchor](../anchor/) variant in the same example where present.
