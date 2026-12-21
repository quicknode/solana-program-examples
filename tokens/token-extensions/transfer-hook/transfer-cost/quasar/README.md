# Transfer Hook - Transfer Cost (Quasar)

Charge an additional fee on each transfer via hook logic.

See also: the [repository catalog](../../../../../README.md).

## Major concepts

- Transfer hook
- Fee collection on transfer

## How the fee is charged

The fee is one lamport of wrapped SOL for each unit of the token transferred. A hook cannot take
SOL from the sender directly, because the sender's signature does not reach the hook. Instead:

- Every holder of a token that uses this hook approves the hook's `delegate` account (seeds
  `"delegate"`) to spend their wrapped SOL.
- On each transfer the hook, signing as the delegate, moves the fee from the sender's wrapped SOL
  token account to the delegate's wrapped SOL token account.

A transfer fails if the sender has not approved the delegate, or has too little wrapped SOL.

## The extra accounts

The hook needs seven accounts beyond the five every hook is passed. Setting up the hook accounts
for a token writes them to the token's ExtraAccountMetaList, in the format of
`spl-tlv-account-resolution`, and the Token Extensions program works each one out from that list
during a transfer. They are the same seven, in the same order, as the Anchor versions store:

| Index | Account | How it is found |
| --- | --- | --- |
| 5 | Wrapped SOL mint | Fixed address |
| 6 | Token Program | Fixed address |
| 7 | Associated token program | Fixed address |
| 8 | `delegate` | Seeds `"delegate"` |
| 9 | The delegate's wrapped SOL token account | Associated token account of account 8 |
| 10 | The sender's wrapped SOL token account | Associated token account of account 3, the owner |
| 11 | The token's counter | Seeds `"counter"` and account 1, the mint |

## Which transfers the hook charges

The hook charges only when both of these hold:

- The source token account's `transferring` flag is set, which the Token Extensions program does
  for the length of its call into a transfer hook. The hook also checks that the account is owned
  by the Token Extensions program and belongs to the mint and owner passed in. A direct call
  fails with `TransferError::IsNotCurrentlyTransferring`.
- The mint being transferred names this program as its transfer hook. Otherwise the hook fails
  with `TransferError::MintDoesNotUseThisHook`.

The second check matters because the flag does not say which hook is being called. Without it,
another mint's hook program could call this one during its own transfer and charge a wallet that
never sent this token.

## One counter per token

Each token that uses this hook has its own counter account, at the address derived from the seeds
`"counter"` and the token's mint address. Setting up the hook accounts for a token creates that
token's counter, and the hook adds to it on each transfer of that token. Any number of tokens can
use one deployed copy of the program, and a transfer of one token does not change another token's
count.

The count is a `u64`, so it cannot fill up in practice. The hook fails if adding one would overflow
the count, so a count that could fill up would stop every transfer of the token.

## Setup

From `tokens/token-extensions/transfer-hook/transfer-cost/quasar/`:

```bash
quasar build
```

Prerequisites: [Quasar](https://quasar-lang.com/docs) CLI and [Agave](https://docs.anza.xyz/) toolchain (see `Quasar.toml`).

## Testing

In-process tests via **Quasar SVM** (`quasar-svm` in `Quasar.toml`):

```bash
cargo test
```

Tests invoke instruction handlers and assert onchain state. No local validator. One test sends an
ordinary transfer to the Token Extensions program, which reads the list, finds the seven accounts
and calls the hook.

## Usage

Read `src/` and `Quasar.toml`. Compare with the [Anchor](../anchor/) variant in the same example where present.
