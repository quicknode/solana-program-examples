# PDA Mint Authority

The same as the [NFT Minter](../nft-minter) example, except the **[mint](https://solana.com/docs/terminology#token-mint) authority** is a [PDA](https://solana.com/docs/terminology#program-derived-address-pda) rather than a system [account](https://solana.com/docs/terminology#account) belonging to the payer.

💡 Notice the use of `invoke_signed` for [CPIs](https://solana.com/docs/terminology#cross-program-invocation-cpi).

## Creating the mint at an address anyone can fund

The mint is at a program derived address, so anyone can work the address out and send SOL to it before the token exists. The System Program's `CreateAccount` refuses an address that already holds lamports. The programs handle both cases: `CreateAccount` for an empty address, and otherwise a top-up to the rent minimum followed by `Allocate` and `Assign`. The Anchor v1 version gets this from Anchor's `init`, the Quasar version from `quasar_lang::system::create`, and the Anchor version does it by hand in `handle_create_token`.

## Who can create the token

Only the program's upgrade authority, the wallet that deployed the program and can replace its code. The program has one token, at a fixed address, and it is created once. Its name, symbol and URI (Anchor versions) and its decimals (Quasar version) are whatever the creator passes, and the program has no instruction to change them. If any wallet could call `create_token` (`create_mint` in the Quasar version), the first caller after deployment would choose them for good.

The instruction takes the program's `ProgramData` account, where the loader stores the upgrade authority, and fails with `NotUpgradeAuthority` unless the `payer` is that wallet. The upgrade authority already controls the program's code, so this trusts nobody new.

## One PDA or two

The Anchor versions use one PDA, `["mint"]`, as both the mint and its mint authority. The Quasar version uses a second PDA, `["mint_authority"]`, as the authority, because Quasar 0.2.0 cannot safely pass one account as both the mint and the signer of a `MintTo` call. The [Quasar README](quasar/README.md#why-a-separate-mint-authority) explains why and what Quasar would need.

## Who can mint

Anyone. The mint instruction (`mint_token` in the Anchor versions, `mint_tokens` in the Quasar version) has no check on the caller: any wallet can call it and receive any amount of the token. The example shows only how a program signs for a mint whose authority is a PDA. It does not decide who is allowed to mint or how much.

A real program adds its own rule before the `mint_to` CPI. Common ones are an admin account that must sign, a fixed maximum supply, or minting only in exchange for a payment. Without a rule, a token created this way has no scarcity.
