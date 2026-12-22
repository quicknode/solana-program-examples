# Transfer Hook - Transfer Cost (Quasar)

A transfer hook that charges the sender a fee in wrapped SOL on every transfer of a token, and
counts the transfers.

See also: the [repository catalog](../../../../../README.md).

## Major concepts

- **Transfer hook**: a program the Token Extensions Program calls during every transfer of a mint
  that names it. The call fails or succeeds with the transfer.
- **Delegate**: the PDA with seeds `"delegate"`. The sender's signature does not reach a transfer
  hook, so the hook cannot take SOL from the sender's wallet. Each holder approves the delegate
  PDA to spend their wrapped SOL, and the hook signs as that PDA to collect the fee. One delegate
  serves every mint that uses the hook.
- **Counter**: an account at the PDA with seeds `"counter"` and the mint's address. It holds how
  many times that token has been transferred, as a `u64`, and its PDA bump. Each mint has its own
  counter, so any number of tokens can use one deployed copy of the program.
- **ExtraAccountMetaList**: an account at the PDA with seeds `"extra-account-metas"` and the
  mint's address. It lists the accounts the hook needs beyond the five every hook is passed, in
  the format of `spl-tlv-account-resolution`. The Token Extensions Program reads it during a
  transfer, works out each account's address and passes the accounts to the hook.

## Setting up a token

Anyone calls `initialize_extra_account_meta_list()` once for a mint. The caller pays the rent of
two new accounts: the mint's counter, starting at zero, and the mint's ExtraAccountMetaList. The
list names seven accounts, the same seven in the same order as the Anchor versions store. In the
hook call they are accounts 5 to 11:

- 5: the wrapped SOL mint, at its fixed address
- 6: the Classic Token Program, which wrapped SOL belongs to
- 7: the associated token program
- 8: the delegate, found from the seed `"delegate"`
- 9: the delegate's wrapped SOL token account, which collects the fees. It is the associated
  token account of account 8.
- 10: the sender's wrapped SOL token account, which pays the fee. It is the associated token
  account of account 3, the owner of the source token account.
- 11: the mint's counter, found from the seed `"counter"` and account 1, the mint

Before a holder can send the token, they approve the delegate PDA to spend wrapped SOL from their
associated token account, with the Classic Token Program's `Approve` instruction. The delegate's
wrapped SOL associated token account must also exist.

## What a transfer costs

When Bob sends Alice 40 minor units of the token, the Token Extensions Program calls
`transfer_hook()` with an amount of 40. The handler:

- adds one to the mint's counter, and fails with `CounterOverflow` if the count is at its
  maximum
- moves 40 lamports of wrapped SOL from Bob's wrapped SOL token account to the delegate's,
  signing as the delegate PDA

The fee is one lamport of wrapped SOL for each minor unit of the token. If Bob has not approved
the delegate PDA, has approved less than the fee, or holds less wrapped SOL than the fee, the
Classic Token Program refuses the fee transfer, and Bob's transfer of the token fails with it.

## Which calls the hook accepts

Anyone can send `transfer_hook()` to the program directly. The handler charges only when both of
these hold:

- The source token account's transferring flag is set, which the Token Extensions Program does
  for the length of its call into a transfer hook. Otherwise the handler fails with
  `IsNotCurrentlyTransferring`.
- The mint being transferred names this program as its transfer hook. Otherwise the handler
  fails with `MintDoesNotUseThisHook`.

The flag does not say which hook is being called. Without the second check, the hook program of
another mint could call this one during its own transfer and charge a wallet that never sent this
token.

The handler also fails unless the source token account belongs to the mint and the owner passed
in, the destination token account belongs to the mint, the fee token is wrapped SOL
(`FeeTokenIsNotWrappedSol`), both wrapped SOL token accounts belong to the delegate and the owner,
and the counter is the mint's own.

## Setup

From `tokens/token-extensions/transfer-hook/transfer-cost/quasar/`:

```bash
quasar build
```

Prerequisites: the [Quasar](https://quasar-lang.com/docs) CLI and the [Agave](https://docs.anza.xyz/) CLI.

## Testing

In-process tests via **Mollusk** (`framework = "mollusk"` in `Quasar.toml`). They run the
program that `quasar build` writes to `target/deploy/`, with the Token Extensions Program, the
Classic Token Program and the associated token program loaded beside it, so build first:

```bash
quasar build
quasar test
```

The tests send `TransferChecked` instructions to the Token Extensions Program, which reads the
list, finds the seven accounts and calls `transfer_hook()`, and they check the token balances, the
wrapped SOL balances and the count afterwards. Other tests call `transfer_hook()` directly, as an
attacker would, and check that it refuses. No local validator.

## Usage

The account constraints and handlers are in `src/instructions/`, the counter and the PDA seeds in
`src/state.rs`, and the list's encoding in `src/extra_account_metas.rs`. The same program in Anchor
is in [`../anchor`](../anchor/) and [`../anchor-v1`](../anchor-v1/).
