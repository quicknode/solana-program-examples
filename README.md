# Solana Program Examples

![Quicknode Solana Program Examples](assets/banner.png?v=1)

_The largest actively maintained set of Solana programs ('smart contracts') on the internet._

**58 examples, 208 implementations across six frameworks, over 1,000 tests, and 71 Kani model checks.** The same program is written in several frameworks so you can compare them side by side, every example builds and passes its tests in CI, and the examples are kept on current versions of Anchor and Quasar.

[![Anchor v1](../../actions/workflows/anchor-v1.yml/badge.svg)](../../actions/workflows/anchor-v1.yml) [![Anchor v2](../../actions/workflows/anchor.yml/badge.svg)](../../actions/workflows/anchor.yml) [![Quasar](../../actions/workflows/quasar.yml/badge.svg)](../../actions/workflows/quasar.yml) [![Pinocchio](../../actions/workflows/pinocchio.yml/badge.svg)](../../actions/workflows/pinocchio.yml) [![Native](../../actions/workflows/native.yml/badge.svg)](../../actions/workflows/native.yml) [![ASM](../../actions/workflows/solana-asm.yml/badge.svg)](../../actions/workflows/solana-asm.yml)

Each example is available in one or more of the following frameworks.

**Write your programs in Anchor v1, Anchor v2 or Quasar.** All three check accounts for you: you declare what each account must be (its owner, its signer, its type, the seeds of its PDA) and the framework generates the checks and rejects any transaction that breaks them. A missing check is the most common way a Solana program loses funds, and these frameworks make it hard to forget one. Their programs are also far easier to read, review and audit.

- [⚓ Anchor v1](https://www.anchor-lang.com/) - the most popular framework for Solana development, in its current major version. Lives in `anchor-v1/`. Install with `avm install 1.2.1 && avm use 1.2.1`, build with `anchor build`, test with `anchor test`.
- [⚓ Anchor v2](https://www.anchor-lang.com/) - the next major version of Anchor, a ground-up rewrite that is not yet released. Lives in `anchor/`, alongside the v1 copy of the same example, and builds on the release candidate: install with `cargo install anchor-cli --version 2.0.0-rc.4 --locked`, then the same `anchor build` / `anchor test`.
- [💫 Quasar](https://quasar-lang.com/docs) - a newer, more performant framework with Anchor-compatible ergonomics. Build with `quasar build`, test with `quasar test`.
The remaining three are here so you can see what those frameworks do for you, by comparing the same program written without them. Pinocchio, native Rust and assembly leave every account check to you, and in an unaudited program written by hand some of them will be missing. Unless you are on the small number of teams with the experience and audit budget to write and review programs at that level, don't ship them.

- [🤥 Pinocchio](https://github.com/anza-xyz/pinocchio) - a zero-copy, zero-allocation library for Solana programs. Build with `cargo build-sbf --manifest-path=./program/Cargo.toml`, test with `cargo test --manifest-path=./program/Cargo.toml`.
- [🦀 Native Rust](https://docs.anza.xyz/) - vanilla Rust using Solana's native crates. Build with `cargo build-sbf --manifest-path=./program/Cargo.toml`, test with `cargo test --manifest-path=./program/Cargo.toml`.
- [🧬 ASM](https://github.com/blueshift-gg/sbpf) - hand-written sBPF assembly built with the `sbpf` toolchain. Build with `sbpf build`, test with `cargo test`.

## Learn how these programs work

<a href="https://solanabook.org"><img src="assets/book-cover.png" alt="Building Financial Software on Solana, by Mike MacCana" width="200" align="left"></a>

[Building Financial Software on Solana](https://solanabook.org) walks through every finance program here: the market design behind it, the attacks it defends against, and the code. [Download it free](https://solanabook.org), or buy the paperback from [Amazon](https://www.amazon.com/dp/B0HMJSSB95), [Barnes & Noble](https://www.barnesandnoble.com/w/building-financial-software-on-solana-mike-maccana/1151680819) and independent booksellers.

<br clear="left">

## Getting started

The examples are grouped into [Financial software](#financial-software-defi), [Single concept examples](#single-concept-examples), [Tokens](#tokens), [Token Extensions](#token-extensions), [NFTs](#nfts), [Compression](#compression), and [Tools](#tools), followed by an [FAQ](#faq).

New to Solana? Start with [Hello Solana](#hello-solana), then [Escrow](#escrow), the best first finance program.

You need [Rust](https://www.rust-lang.org/tools/install), [Solana CLI](https://docs.anza.xyz/cli/install), [Anchor](https://www.anchor-lang.com/docs/installation), and [pnpm](https://pnpm.io/installation) installed. Clone the repo and `cd` into any example directory, then run its tests with the command for that framework (shown above) - for an Anchor example, `anchor test`. `pnpm` is used for repo-wide formatting and linting, not for running an example's tests.

To deploy to mainnet or devnet you'll need an RPC endpoint. [Quicknode](https://www.quicknode.com/chains/solana) provides Solana endpoints - create one and set it as your cluster in `Anchor.toml` or with `solana config set --url <your-endpoint>`.

## Financial software ("DeFi")

The programs are examples of common financial primitives on Solana. As well as tests these all have [Kani](https://github.com/model-checking/kani) model checks. Every finance program ships with Kani harnesses that check its arithmetic invariants exhaustively over the inputs each harness declares. Kani marks a harness with `#[kani::proof]`, which is why each program's directory is `kani-proofs/` and the harnesses are named `proof_*`; each one is a model check. See each program's `kani-proofs/` directory for the harnesses and what they check.

### Escrow

**Start here - the best first finance program to learn on Solana.** A neutral account that holds funds until both sides deliver, like a real-estate escrow or a lawyer's trust account. The maker deposits token A and names how much token B they want; when a taker supplies token B, the program swaps both in a single all-or-nothing transaction. This swap is the core idea behind every onchain exchange.

[⚓ Anchor v1](./finance/escrow/anchor-v1) [⚓ Anchor v2](./finance/escrow/anchor) [💫 Quasar](./finance/escrow/quasar) [🦀 Native](./finance/escrow/native)

📖 Book: Chapter 11, [*Escrow*](https://solanabook.org)

🎬 Video: [Build a Solana program (smart contract) in 30 minutes](https://www.youtube.com/watch?v=B5eBWWQfQuM)

### Lending

A borrow/lend market like Solend or Kamino: suppliers deposit a token and receive share tokens whose exchange rate rises as borrowers pay interest, borrowers post those shares as collateral to draw a different token against it up to a loan-to-value limit, and liquidators close part of any position that crosses its health threshold. Interest accrues through a utilization-based rate curve and a cumulative index, so no per-account accrual loop is needed.

[⚓ Anchor v1](./finance/lending/anchor-v1) [⚓ Anchor v2](./finance/lending/anchor) [💫 Quasar](./finance/lending/quasar)

📖 Book: Chapter 17, [*Lending and Borrowing*](https://solanabook.org)

### Order Book based Exchange

A typical NYSE/NASDAQ-style order book-based exchange. Buyers post **bids** (the price they'll pay), sellers post **asks** (the price they'll accept), and a trade happens when a bid and an ask meet. The exchange operator collects fees from trading. Similar to popular Solana exchanges like Openbook and Phoenix.

[⚓ Anchor v1](./finance/order-book/anchor-v1) [⚓ Anchor v2](./finance/order-book/anchor) [💫 Quasar](./finance/order-book/quasar)

📖 Book: Chapter 14, [*The Order Book Exchange*](https://solanabook.org)

🎬 Video: [How to make a crypto exchange on Solana](https://www.youtube.com/watch?v=ioFkpaKHXgg)

### AMM based Exchange

An exchange with no order book: swaps fill instantly against a shared liquidity pool funded by **liquidity providers**, who earn a cut of the trading fees. Prices are set algorithmically by the pool's balances. Anyone can create a pool, add or remove liquidity, and swap tokens, with slippage protection on every trade. Similar to Solana exchanges like Raydium and Orca.

[⚓ Anchor v1](./finance/token-swap/anchor-v1) [⚓ Anchor v2](./finance/token-swap/anchor) [💫 Quasar](./finance/token-swap/quasar)

📖 Book: Chapter 15, [*The Constant-Product AMM*](https://solanabook.org)

### Prop AMM

A **proprietary AMM**: a market-making firm funds a venue with its own capital and quotes both sides of it, selling the base token at the oracle price plus a spread and buying it back at the oracle price minus the spread. No pricing curve, no liquidity providers, no pool shares: the operator is the only capital in the market, can re-quote or pull its quotes at will, and earns the spread instead of a fee. Because the price comes from an oracle rather than the pool's balances, trades have no price impact and nothing to sandwich. This is the design behind venues like Lifinity, SolFi, and HumidiFi, which fill most Solana swap volume through Jupiter routing.

[⚓ Anchor v1](./finance/prop-amm/anchor-v1) [⚓ Anchor v2](./finance/prop-amm/anchor) [💫 Quasar](./finance/prop-amm/quasar)

📖 Book: Chapter 16, [*The Prop AMM*](https://solanabook.org)

### Managed Fund

*Formerly **Vault Strategy**. Some platforms call this product a vault or a vault strategy; the example was renamed to use the finance term.*

A managed investment fund onchain, the equivalent of a mutual fund. Investors deposit USDC for shares, a manager allocates the pool across a basket of assets (here, stocks like TSLAx and NVDAx), and each share's value tracks the fund's net asset value. The manager earns a management fee, and investors redeem a proportional slice of the underlying assets.

[⚓ Anchor v1](./finance/managed-fund/anchor-v1) [⚓ Anchor v2](./finance/managed-fund/anchor) [💫 Quasar](./finance/managed-fund/quasar)

📖 Book: Chapter 18, [*The Managed Fund*](https://solanabook.org)

🎬 Video: [Building a Managed Fund](https://www.youtube.com/watch?v=G7z7xsDyoRk)

### Betting Market

Parimutuel (pooled) prediction market - an admin opens an event with multiple outcomes, bettors stake tokens on an outcome, and at settlement the losing pool (minus a protocol fee) is split among winners in proportion to their stake.

[⚓ Anchor v1](./finance/betting-market/anchor-v1) [⚓ Anchor v2](./finance/betting-market/anchor) [💫 Quasar](./finance/betting-market/quasar)

📖 Book: Chapter 13, [*The Betting Market*](https://solanabook.org)

🎬 Video: [How to build a PolyMarket/Kalshi style betting market on Solana](https://www.youtube.com/watch?v=jE3-IA1FBs0)


### Options

A fully collateralized, physically settled **options** venue. A writer posts the whole of what a holder could ever claim (the underlying for a **call**, the strike in USDC for a **put**) and lists the option at a premium; a buyer pays the premium and becomes the holder; the holder may **exercise** at any time before expiry, paying the strike for the underlying (or delivering the underlying for the strike); after expiry the writer reclaims whatever was not exercised. Because the collateral is always in the vault, no position can be under water, so there is no margin, no liquidator, and no oracle. The venue earns a fee on every premium.

[⚓ Anchor v1](./finance/options/anchor-v1) [⚓ Anchor v2](./finance/options/anchor) [💫 Quasar](./finance/options/quasar)

📖 Book: Chapter 19, [*Options*](https://solanabook.org)

### Perpetual Futures

A perpetual futures exchange: a venue for making leveraged bets on an asset's price without ever owning the asset. Traders post collateral and open a **long** (betting the price rises) or **short** (betting it falls) sized up to several times their collateral; their profit or loss tracks the price move and is paid in the collateral token. Rather than matching buyers to sellers, every trade is against a shared **liquidity pool** that other users fund and that is the counterparty to all of it: the pool pays winners and keeps losers' collateral, and its providers earn the trading and funding fees in return. The price comes from an oracle, positions accrue a funding fee over time, and anyone can **liquidate** a position whose collateral can no longer cover its loss. This is the design behind venues like Jupiter Perpetuals and GMX.

[⚓ Anchor v1](./finance/perpetual-futures/anchor-v1) [⚓ Anchor v2](./finance/perpetual-futures/anchor) [💫 Quasar](./finance/perpetual-futures/quasar)

📖 Book: Chapter 20, [*Perpetual Futures*](https://solanabook.org)

### Fundraiser

Onchain crowdfunding, like Kickstarter or GoFundMe. A creator sets a target amount in a chosen token, and contributors deposit into the fundraiser's account until the goal is reached.

[⚓ Anchor v1](./finance/fundraiser/anchor-v1) [⚓ Anchor v2](./finance/fundraiser/anchor) [💫 Quasar](./finance/fundraiser/quasar)

📖 Book: Chapter 12, [*The Fundraiser*](https://solanabook.org)

## Single concept examples

### Hello Solana

A minimal program that logs a greeting.

[⚓ Anchor v1](./basics/hello-solana/anchor-v1) [⚓ Anchor v2](./basics/hello-solana/anchor) [💫 Quasar](./basics/hello-solana/quasar) [🤥 Pinocchio](./basics/hello-solana/pinocchio) [🦀 Native](./basics/hello-solana/native) [🧬 ASM](./basics/hello-solana/asm)

### Account Data

Store and retrieve data using Solana accounts.

[⚓ Anchor v1](./basics/account-data/anchor-v1) [⚓ Anchor v2](./basics/account-data/anchor) [💫 Quasar](./basics/account-data/quasar) [🤥 Pinocchio](./basics/account-data/pinocchio) [🦀 Native](./basics/account-data/native)

### Counter

Use a [PDA](https://solana.com/docs/terminology#program-derived-address-pda) to store global state - a counter that increments when called.

[⚓ Anchor v1](./basics/counter/anchor-v1) [⚓ Anchor v2](./basics/counter/anchor) [💫 Quasar](./basics/counter/quasar) [🤥 Pinocchio](./basics/counter/pinocchio) [🦀 Native](./basics/counter/native)

### Favorites

Save and update per-user state, ensuring users can only modify their own data.

[⚓ Anchor v1](./basics/favorites/anchor-v1) [⚓ Anchor v2](./basics/favorites/anchor) [💫 Quasar](./basics/favorites/quasar) [🤥 Pinocchio](./basics/favorites/pinocchio) [🦀 Native](./basics/favorites/native)

### Checking Accounts

Validate that accounts provided in incoming [instructions](https://solana.com/docs/terminology#instruction) meet specific criteria.

[⚓ Anchor v1](./basics/checking-accounts/anchor-v1) [⚓ Anchor v2](./basics/checking-accounts/anchor) [💫 Quasar](./basics/checking-accounts/quasar) [🤥 Pinocchio](./basics/checking-accounts/pinocchio) [🦀 Native](./basics/checking-accounts/native) [🧬 ASM](./basics/checking-accounts/asm)

### Close Account

Close an account and reclaim its [lamports](https://solana.com/docs/terminology#lamport).

[⚓ Anchor v1](./basics/close-account/anchor-v1) [⚓ Anchor v2](./basics/close-account/anchor) [💫 Quasar](./basics/close-account/quasar) [🤥 Pinocchio](./basics/close-account/pinocchio) [🦀 Native](./basics/close-account/native)

### Create Account

Create new accounts on the blockchain.

[⚓ Anchor v1](./basics/create-account/anchor-v1) [⚓ Anchor v2](./basics/create-account/anchor) [💫 Quasar](./basics/create-account/quasar) [🤥 Pinocchio](./basics/create-account/pinocchio) [🦀 Native](./basics/create-account/native) [🧬 ASM](./basics/create-account/asm)

### Cross-Program Invocation

Call one program from another - the hand program invokes the lever program to toggle a switch.

[⚓ Anchor v1](./basics/cross-program-invocation/anchor-v1) [⚓ Anchor v2](./basics/cross-program-invocation/anchor) [💫 Quasar](./basics/cross-program-invocation/quasar) [🦀 Native](./basics/cross-program-invocation/native)

### PDA Rent Payer

Use a PDA to pay [rent](https://solana.com/docs/terminology#rent) for creating a new account.

[⚓ Anchor v1](./basics/pda-rent-payer/anchor-v1) [⚓ Anchor v2](./basics/pda-rent-payer/anchor) [💫 Quasar](./basics/pda-rent-payer/quasar) [🤥 Pinocchio](./basics/pda-rent-payer/pinocchio) [🦀 Native](./basics/pda-rent-payer/native)

### Processing Instructions

Add parameters to an [instruction handler](https://solana.com/docs/terminology#instruction-handler) and use them.

[⚓ Anchor v1](./basics/processing-instructions/anchor-v1) [⚓ Anchor v2](./basics/processing-instructions/anchor) [💫 Quasar](./basics/processing-instructions/quasar) [🤥 Pinocchio](./basics/processing-instructions/pinocchio) [🦀 Native](./basics/processing-instructions/native)

### Program Derived Addresses

Store and retrieve state using PDAs as deterministic account addresses.

[⚓ Anchor v1](./basics/program-derived-addresses/anchor-v1) [⚓ Anchor v2](./basics/program-derived-addresses/anchor) [💫 Quasar](./basics/program-derived-addresses/quasar) [🤥 Pinocchio](./basics/program-derived-addresses/pinocchio) [🦀 Native](./basics/program-derived-addresses/native)

### Resizing Accounts

Grow or shrink an account after it has been created, a process Solana calls **realloc** (reallocation): the account's data is resized and its rent-exempt balance topped up or refunded to match.

[⚓ Anchor v1](./basics/resizing-accounts/anchor-v1) [⚓ Anchor v2](./basics/resizing-accounts/anchor) [💫 Quasar](./basics/resizing-accounts/quasar) [🤥 Pinocchio](./basics/resizing-accounts/pinocchio) [🦀 Native](./basics/resizing-accounts/native)

### Rent

Calculate an account's size to determine the minimum rent-exempt balance.

[⚓ Anchor v1](./basics/rent/anchor-v1) [⚓ Anchor v2](./basics/rent/anchor) [💫 Quasar](./basics/rent/quasar) [🤥 Pinocchio](./basics/rent/pinocchio) [🦀 Native](./basics/rent/native)

### Transfer SOL

Send SOL between two accounts.

[⚓ Anchor v1](./basics/transfer-sol/anchor-v1) [⚓ Anchor v2](./basics/transfer-sol/anchor) [💫 Quasar](./basics/transfer-sol/quasar) [🤥 Pinocchio](./basics/transfer-sol/pinocchio) [🦀 Native](./basics/transfer-sol/native) [🧬 ASM](./basics/transfer-sol/asm)

### Transaction v1

Store a 3,000 byte document in one instruction using Solana's v1 transaction format, live on mainnet since September 2026: 4,096 bytes instead of 1,232, and a transaction config in the message in place of ComputeBudget instructions. The program needs no change for v1; the LiteSVM tests are what build the v1 transactions, and they show the config fields one by one.

[⚓ Anchor v1](./basics/transaction-v1/anchor-v1) [⚓ Anchor v2](./basics/transaction-v1/anchor)

### Pyth Price Feeds

An **oracle** brings real-world market prices - a dollar, a stock, a token - [onchain](https://solana.com/docs/terminology#onchain), like a Bloomberg terminal feeding live quotes. [Pyth](https://pyth.network/) publishes low-latency prices from institutional sources, each in its own price feed account. This example reads a feed and logs its price, confidence interval, and exponent - the building block an AMM, lending market, or vault uses to value assets.

[⚓ Anchor v1](./basics/pyth/anchor-v1) [⚓ Anchor v2](./basics/pyth/anchor) [💫 Quasar](./basics/pyth/quasar)

## Tokens

### Create Token

Create a token mint with a symbol and icon.

[⚓ Anchor v1](./tokens/create-token/anchor-v1) [⚓ Anchor v2](./tokens/create-token/anchor) [💫 Quasar](./tokens/create-token/quasar) [🦀 Native](./tokens/create-token/native)

### Token Minter

Mint tokens from inside your own program using the [Classic Token Program](https://solana.com/docs/terminology#token-program).

[⚓ Anchor v1](./tokens/token-minter/anchor-v1) [⚓ Anchor v2](./tokens/token-minter/anchor) [💫 Quasar](./tokens/token-minter/quasar) [🦀 Native](./tokens/token-minter/native)

### Transfer Tokens

Transfer tokens between accounts.

[⚓ Anchor v1](./tokens/transfer-tokens/anchor-v1) [⚓ Anchor v2](./tokens/transfer-tokens/anchor) [💫 Quasar](./tokens/transfer-tokens/quasar) [🦀 Native](./tokens/transfer-tokens/native)

### PDA Mint Authority

Mint tokens using a PDA as the mint authority, so your program controls token issuance.

[⚓ Anchor v1](./tokens/pda-mint-authority/anchor-v1) [⚓ Anchor v2](./tokens/pda-mint-authority/anchor) [💫 Quasar](./tokens/pda-mint-authority/quasar) [🦀 Native](./tokens/pda-mint-authority/native)

### External Delegate Token Master

Control token transfers using an external secp256k1 delegate signature.

[⚓ Anchor v1](./tokens/external-delegate-token-master/anchor-v1) [⚓ Anchor v2](./tokens/external-delegate-token-master/anchor) [💫 Quasar](./tokens/external-delegate-token-master/quasar)

## Token Extensions

### Basics

Create token mints, mint tokens, and transfer tokens using [Token Extensions](https://solana.com/docs/terminology#token-extensions-program).

[⚓ Anchor v1](./tokens/token-extensions/basics/anchor-v1) [⚓ Anchor v2](./tokens/token-extensions/basics/anchor) [💫 Quasar](./tokens/token-extensions/basics/quasar)

### CPI Guard

Prevent certain token actions from occurring within [cross-program invocations](https://solana.com/docs/terminology#cross-program-invocation-cpi).

[⚓ Anchor v1](./tokens/token-extensions/cpi-guard/anchor-v1) [⚓ Anchor v2](./tokens/token-extensions/cpi-guard/anchor) [💫 Quasar](./tokens/token-extensions/cpi-guard/quasar)

### Default Account State

Create new [token accounts](https://solana.com/docs/terminology#token-account) that are frozen by default.

[⚓ Anchor v1](./tokens/token-extensions/default-account-state/anchor-v1) [⚓ Anchor v2](./tokens/token-extensions/default-account-state/anchor) [💫 Quasar](./tokens/token-extensions/default-account-state/quasar) [🦀 Native](./tokens/token-extensions/default-account-state/native)

### Group Pointer

Create tokens that belong to larger groups using the Group Pointer extension.

[⚓ Anchor v1](./tokens/token-extensions/group/anchor-v1) [⚓ Anchor v2](./tokens/token-extensions/group/anchor) [💫 Quasar](./tokens/token-extensions/group/quasar)

### Immutable Owner

Create token accounts whose owning program cannot be changed.

[⚓ Anchor v1](./tokens/token-extensions/immutable-owner/anchor-v1) [⚓ Anchor v2](./tokens/token-extensions/immutable-owner/anchor) [💫 Quasar](./tokens/token-extensions/immutable-owner/quasar)

### Interest Bearing Tokens

Create tokens that show an interest calculation, updating their displayed balance over time.

[⚓ Anchor v1](./tokens/token-extensions/interest-bearing/anchor-v1) [⚓ Anchor v2](./tokens/token-extensions/interest-bearing/anchor) [💫 Quasar](./tokens/token-extensions/interest-bearing/quasar)

### Memo Transfer

Require all transfers to include a descriptive memo.

[⚓ Anchor v1](./tokens/token-extensions/memo-transfer/anchor-v1) [⚓ Anchor v2](./tokens/token-extensions/memo-transfer/anchor) [💫 Quasar](./tokens/token-extensions/memo-transfer/quasar)

### Onchain Metadata

Store metadata directly inside the token [mint account](https://solana.com/docs/terminology#token-mint), without needing additional programs.

[⚓ Anchor v1](./tokens/token-extensions/metadata/anchor-v1) [⚓ Anchor v2](./tokens/token-extensions/metadata/anchor)

### Mint Close Authority

Allow a designated account to close a token mint.

[⚓ Anchor v1](./tokens/token-extensions/mint-close-authority/anchor-v1) [⚓ Anchor v2](./tokens/token-extensions/mint-close-authority/anchor) [💫 Quasar](./tokens/token-extensions/mint-close-authority/quasar) [🦀 Native](./tokens/token-extensions/mint-close-authority/native)

### Multiple Extensions

Use multiple Token Extensions on a single mint at once.

[🦀 Native](./tokens/token-extensions/multiple-extensions/native)

### Non-Transferable Tokens

Create tokens that cannot be transferred between accounts.

[⚓ Anchor v1](./tokens/token-extensions/non-transferable/anchor-v1) [⚓ Anchor v2](./tokens/token-extensions/non-transferable/anchor) [💫 Quasar](./tokens/token-extensions/non-transferable/quasar) [🦀 Native](./tokens/token-extensions/non-transferable/native)

### Permanent Delegate

Create tokens that remain under the control of a designated account, even when transferred elsewhere.

[⚓ Anchor v1](./tokens/token-extensions/permanent-delegate/anchor-v1) [⚓ Anchor v2](./tokens/token-extensions/permanent-delegate/anchor) [💫 Quasar](./tokens/token-extensions/permanent-delegate/quasar)

### Transfer Fee

Create tokens with a built-in transfer fee.

[⚓ Anchor v1](./tokens/token-extensions/transfer-fee/anchor-v1) [⚓ Anchor v2](./tokens/token-extensions/transfer-fee/anchor) [💫 Quasar](./tokens/token-extensions/transfer-fee/quasar) [🦀 Native](./tokens/token-extensions/transfer-fee/native)

### Transfer Hook - Hello World

A minimal transfer hook that executes custom logic on every token transfer.

[⚓ Anchor v1](./tokens/token-extensions/transfer-hook/hello-world/anchor-v1) [⚓ Anchor v2](./tokens/token-extensions/transfer-hook/hello-world/anchor) [💫 Quasar](./tokens/token-extensions/transfer-hook/hello-world/quasar)

### Transfer Hook - Counter

Count how many times tokens have been transferred.

[⚓ Anchor v1](./tokens/token-extensions/transfer-hook/counter/anchor-v1) [⚓ Anchor v2](./tokens/token-extensions/transfer-hook/counter/anchor) [💫 Quasar](./tokens/token-extensions/transfer-hook/counter/quasar)

### Transfer Hook - Account Data as Seed

Use token account owner data as seeds to derive extra accounts in a transfer hook.

[⚓ Anchor v1](./tokens/token-extensions/transfer-hook/account-data-as-seed/anchor-v1) [⚓ Anchor v2](./tokens/token-extensions/transfer-hook/account-data-as-seed/anchor) [💫 Quasar](./tokens/token-extensions/transfer-hook/account-data-as-seed/quasar)

### Transfer Hook - Allow List

Only let tokens reach wallets on the mint's allow list. Each allowed wallet is its own account, so the list has no size limit.

[⚓ Anchor v1](./tokens/token-extensions/transfer-hook/allow-list/anchor-v1) [⚓ Anchor v2](./tokens/token-extensions/transfer-hook/allow-list/anchor) [💫 Quasar](./tokens/token-extensions/transfer-hook/allow-list/quasar)

### Transfer Hook - Allow/Block List

Restrict or allow token transfers using an onchain list managed by a list authority.

[⚓ Anchor v1](./tokens/token-extensions/transfer-hook/allow-block-list-token/anchor-v1) [⚓ Anchor v2](./tokens/token-extensions/transfer-hook/allow-block-list-token/anchor) [💫 Quasar](./tokens/token-extensions/transfer-hook/allow-block-list-token/quasar)

### Transfer Hook - Transfer Cost

Charge an additional fee on every token transfer.

[⚓ Anchor v1](./tokens/token-extensions/transfer-hook/transfer-cost/anchor-v1) [⚓ Anchor v2](./tokens/token-extensions/transfer-hook/transfer-cost/anchor) [💫 Quasar](./tokens/token-extensions/transfer-hook/transfer-cost/quasar)

### Transfer Hook - Transfer Switch

Enable or disable token transfers with an onchain switch.

[⚓ Anchor v1](./tokens/token-extensions/transfer-hook/transfer-switch/anchor-v1) [⚓ Anchor v2](./tokens/token-extensions/transfer-hook/transfer-switch/anchor) [💫 Quasar](./tokens/token-extensions/transfer-hook/transfer-switch/quasar)

## NFTs

### Mint NFT

Mint an NFT from inside your own program using the Token and Metaplex Token Metadata programs.

[⚓ Anchor v1](./nft/minter/anchor-v1) [⚓ Anchor v2](./nft/minter/anchor) [💫 Quasar](./nft/minter/quasar) [🦀 Native](./nft/minter/native)

### NFT Operations

Create an NFT collection, mint NFTs, and verify NFTs as part of a collection using Metaplex Token Metadata.

[⚓ Anchor v1](./nft/operations/anchor-v1) [⚓ Anchor v2](./nft/operations/anchor) [💫 Quasar](./nft/operations/quasar)

### NFT Metadata Pointer

Create an NFT using the metadata pointer extension, storing onchain metadata (including custom fields) inside the mint.

[⚓ Anchor v1](./nft/metadata-pointer/anchor-v1) [⚓ Anchor v2](./nft/metadata-pointer/anchor)

## Compression

### cNFT Burn

Burn compressed NFTs.

[⚓ Anchor v1](./compression/cnft-burn/anchor-v1) [⚓ Anchor v2](./compression/cnft-burn/anchor) [💫 Quasar](./compression/cnft-burn/quasar)

### cNFT Vault

Store Metaplex compressed NFTs inside a PDA.

[⚓ Anchor v1](./compression/cnft-vault/anchor-v1) [⚓ Anchor v2](./compression/cnft-vault/anchor) [💫 Quasar](./compression/cnft-vault/quasar)

### Compression Utilities

Work with Metaplex compressed NFTs.

[⚓ Anchor v1](./compression/cutils/anchor-v1) [⚓ Anchor v2](./compression/cutils/anchor) [💫 Quasar](./compression/cutils/quasar)

## Tools

### Shank and Codama

Generate an IDL from a native Rust program with [Shank](https://github.com/metaplex-foundation/shank), then generate a Rust client from that IDL with [Codama](https://github.com/codama-idl/codama).

[🦀 Native](./tools/shank-and-codama/native)

## FAQ

### Is a Solana program the same as a smart contract?

Yes. "Program" is Solana's term for what other chains call a smart contract: code deployed onchain that holds state in accounts and executes instructions. Everything in this repository is a Solana program.

### Which framework should I use to write a Solana program?

[Anchor v1](https://www.anchor-lang.com/), [Anchor v2](https://www.anchor-lang.com/) or [Quasar](https://quasar-lang.com/docs). Anchor v1 is the current stable release and the safe default; Anchor v2 is its successor, still a release candidate; Quasar has Anchor-like ergonomics with lower compute costs. All three generate the account checks (owner, signer, type, PDA seeds) that hand-written programs most often get wrong, which is why every finance program here ships in all three.

Pinocchio, native Rust and assembly are in this repository for comparison, not as a recommendation. Writing a program in them means writing every one of those checks yourself, and a single missed check is usually a critical vulnerability. The code is also much harder to read, so reviewers are less likely to catch the missing check. The compute they save rarely matters as much as the bugs they invite.

### How do I build an escrow on Solana?

Start with the [escrow example](./finance/escrow/anchor/), the best first finance program to learn: one state PDA, one vault, and three instruction handlers that swap two tokens atomically. There is also a [30-minute video walkthrough](https://www.youtube.com/watch?v=B5eBWWQfQuM) building it from scratch.

### Do these examples work with Solana transaction v1?

Yes. A v1 transaction can be 4,096 bytes rather than 1,232, so more instructions fit in a single transaction instead of being split across several and bundled together. Every Anchor v1 and Anchor v2 example's tests send their transactions as v1, and the programs themselves read those transactions as is: programs don't need to change their format for transaction v1.

### Is there a book that explains these programs?

Yes. [Building Financial Software on Solana](https://solanabook.org) gives each finance program here its own chapter, covering the market design, the attacks it defends against, and the code, after a first part on Solana's building blocks and the concepts all financial software shares: integer arithmetic for money, oracles, and how attackers take funds. It is [free to download](https://solanabook.org) and in paperback from [Amazon](https://www.amazon.com/dp/B0HMJSSB95) and [Barnes & Noble](https://www.barnesandnoble.com/w/building-financial-software-on-solana-mike-maccana/1151680819).

### How do I test a Solana program without running a validator?

Use [LiteSVM](https://www.anchor-lang.com/docs/testing/litesvm): Rust integration tests that run the program in-process, orders of magnitude faster than `solana-test-validator`. Every example in this repository tests this way, and `anchor init` scaffolds it by default since Anchor 1.0.

### What is the best way to learn Solana finance programming?

Work through the [finance examples](#financial-software-defi) in order of complexity: [escrow](./finance/escrow/anchor/), then [token swap AMM](./finance/token-swap/anchor/), [order book](./finance/order-book/anchor/), [lending](./finance/lending/anchor/), and [perpetual futures](./finance/perpetual-futures/anchor/). Each README explains the financial mechanics in plain terms before the code.

### Are these examples production-ready?

They are teaching examples: every one builds and passes CI. Every finance program has tests that try the attacks it defends against, such as front-running a pool's creation or cancelling another trader's offer, and assert the program refuses them, and [Kani](https://github.com/model-checking/kani) model checks of its arithmetic. None are audited or deployed to mainnet, so treat them as reference implementations to learn from, not code to deploy as-is.

## Acknowledgements

Big thanks to Joe Caulfield and Solana Foundation for originally creating this repository.

---

**PRs welcome!** Follow the [contributing guidelines](./CONTRIBUTING.md) and see [CHANGELOG.md](./CHANGELOG.md) for release history.
