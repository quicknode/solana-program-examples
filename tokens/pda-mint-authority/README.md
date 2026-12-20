# PDA Mint Authority

The same as the [NFT Minter](../nft-minter) example, except the **[mint](https://solana.com/docs/terminology#token-mint) authority** is a [PDA](https://solana.com/docs/terminology#program-derived-address-pda) rather than a system [account](https://solana.com/docs/terminology#account) belonging to the payer.

💡 Notice the use of `invoke_signed` for [CPIs](https://solana.com/docs/terminology#cross-program-invocation-cpi).

## Creating the mint at an address anyone can fund

The mint is at a program derived address, so anyone can work the address out and send SOL to it before the token exists. The System Program's `CreateAccount` refuses an address that already holds lamports. The programs handle both cases: `CreateAccount` for an empty address, and otherwise a top-up to the rent minimum followed by `Allocate` and `Assign`. The Anchor v1 version gets this from Anchor's `init`, the Quasar version from `init_account`, and the Anchor version does it by hand in `handle_create_token`.

## Who can mint

Anyone. The mint instruction (`mint_token` in the Anchor versions, `mint_tokens` in the Quasar version) has no check on the caller: any wallet can call it and receive any amount of the token. The example shows only how a program signs for a mint whose authority is a PDA. It does not decide who is allowed to mint or how much.

A real program adds its own rule before the `mint_to` CPI. Common ones are an admin account that must sign, a fixed maximum supply, or minting only in exchange for a payment. Without a rule, a token created this way has no scarcity.
