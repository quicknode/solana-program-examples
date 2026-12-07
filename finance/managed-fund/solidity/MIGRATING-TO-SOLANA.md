# Migrating the Managed Fund from Ethereum to Solana

This guide takes the managed fund as Solidity contracts, in this folder, and shows what each part becomes in the Anchor program in [`../anchor`](../anchor/). It is written for a developer who knows Solidity and the EVM and is moving an app to Solana. Ethereum, its layer 2 networks and Monad all run the same EVM, so the starting point is the same whichever of them the app runs on today.

The two versions are the same fund. They have the same participants (Victor the curator, Maria the manager, Alice and Bob the investors), the same rules, and the same numbers: Alice's 900 USDC buys 1.44 TSLAx and 3 NVDAx on both chains, and Bob's 480 USDC buys 450 shares. The tests in `test/ManagedFund.t.sol` are the Solana program's tests, ported scenario by scenario, so every difference below is a difference in how the chain works, not in what the fund does.

## What Stays the Same

The financial design moves across unchanged, and so does most of the arithmetic:

- Shares are priced at net asset value, computed from the holdings the fund has recorded rather than its token balances, which is also the defense against donated tokens inflating the share price.
- Each deposit is swapped into the basket at its target weights in the same transaction, and a deposit leg that buys nothing is refused with `DepositTooSmall`.
- Every swap's minimum output is computed from the Pyth price and the fund's slippage tolerance, never supplied by the caller.
- Anyone may rebalance, the fund sizes the trade, and the trade is refused unless the asset sold is past its target by the rebalance threshold.
- The management fee is minted as shares and rounds up, and a withdrawal pays a proportional slice of every holding in kind and reads no price.

Each `Valuation` function in `contracts/Valuation.sol` has a Rust function of the same purpose in `../anchor/programs/managed-fund/src/oracle.rs`: `assetValueInUsdc` is `asset_value_in_usdc`, `assetValueInUsdcRoundedUp` is `asset_value_in_usdc_rounded_up`, `assetValueShareInUsdcRoundedUp` is `asset_value_share_in_usdc_rounded_up`, and `usdcToAssetAmount` is `usdc_to_asset_amount`. Solidity's `uint256` reverts on overflow by default, so the Solidity version needs no explicit checks. The Solana workspace sets Rust's `overflow-checks`, so an overflow there aborts the transaction too, but the program uses `checked_mul`, `checked_add` and the other `checked_` methods so that an overflow fails with a named error, `MathOverflow`, instead of a panic. OpenZeppelin's `Math.mulDiv(..., Math.Rounding.Ceil)` becomes `div_ceil`.

What changes is where the fund's data lives, who can pass what into a function, how a contract signs, and how prices arrive.

## Data Moves Out of the Contract and Into Accounts

On an EVM chain, every contract is an account that holds both its code and its storage. The fund's data sits in the `ManagedFund` contract's storage slots, and only that contract's code can write them. Each fund is a separate contract, deployed by `FundFactory`.

On Solana, a program's code and its data are kept apart, the way an operating system keeps an executable apart from the files it opens. One deployed copy of the managed-fund program serves every fund. Each fund's data lives in accounts the program owns, at addresses the program derives from seeds, called PDAs (program derived addresses). A PDA is found by hashing the seeds with the program's ID, so anyone holding the seeds can find the account without a lookup table.

Each piece of the Solidity version has a Solana counterpart:

- **`AssetRegistry` contract** becomes a `Registry` account at the PDA with seeds `"registry"` and the curator's address, created by `initialize_registry`. It holds the curator's public key and the PDA's bump.
- **An entry in `AssetRegistry.priceIdOf`** becomes an `ApprovedAsset` account at the PDA with seeds `"approved_asset"`, the registry's address and the token's mint, created by `approve_asset`. A token is approved if that account exists, and not approved if it does not.
- **`FundFactory.createFund(index, ...)`** becomes `initialize_fund(index, ...)`, which creates a `Fund` account at the PDA with seeds `"fund"` and the index. The factory's `fundAt` mapping and its `IndexTaken` check have no counterpart. Creating an account at an address that already holds one fails, so an index can be used once.
- **`ManagedFund`'s storage** becomes the fields of the `Fund` account, among them `manager`, `registry`, `usdc_mint`, `swap_router`, `fee_bps`, `max_slippage_bps`, `rebalance_threshold_bps`, `total_shares`, `usdc_holdings`, `asset_holdings`, `last_fee_accrual_timestamp`, `asset_count` and `total_weight_bps`.
- **Solidity `immutable` values** have no counterpart. Each EVM fund is its own deployed code, so its fixed settings can be compiled into that code. On Solana every fund shares one program, so a fund's fixed settings are fields in its `Fund` account, and they stay fixed because no instruction handler writes them after `initialize_fund`.
- **One `Asset` struct in the `assets` array** becomes an `AssetConfig` account at the PDA with seeds `"asset"`, the fund's address and the asset's index, created by `add_asset`. The holdings stay in the `Fund` account's `asset_holdings` array, so a deposit updates one account rather than one per asset.
- **The `isAsset` mapping and its `DuplicateAsset` check** have no counterpart in the program's code. `add_asset` creates the fund's vault for the token, and a vault already exists for a token the fund holds, so a second `add_asset` for the same token fails when it tries to create that vault.
- **The share token**, which the Solidity fund is by inheriting `ERC20`, becomes a separate share mint at the PDA with seeds `"share_mint"` and the fund's address. The `Fund` PDA is its mint authority, so only the program, signing for the fund, can mint shares.
- **An investor's share balance**, an entry in the fund contract's balance mapping, becomes the investor's own token account for the share mint. `deposit` creates it the first time the investor deposits, with the investor paying.
- **The fund's USDC, TSLAx and NVDAx**, entries for the fund's address in each token contract's balance mapping, become vaults: token accounts for each mint whose owner is the `Fund` PDA. `initialize_fund` creates the USDC vault and each `add_asset` creates that asset's vault.

The two figures show the same step, Maria creating the fund and adding TSLAx and NVDAx, on each chain. On the EVM chain, the fund's data sits inside the `ManagedFund` contract, each mapping entry at a slot the compiler derives by hashing its key, and the fund's balances in the token contracts are slots nobody has written yet.

![Maria creates the fund on an EVM chain](figures/evm-fund-create.svg)

On Solana, the same data is spread across accounts beside the program. An address on the curved line is a public key, which has a private key behind it. An address below the line, with its seeds printed beside it, is a PDA. Maria pays rent for every new account, and the vaults exist, empty, before any investor deposits.

![Maria creates the fund on Solana](figures/solana-fund-create.svg)

On an EVM chain a token is a contract holding everyone's balances. On Solana one shared token program serves every token: a mint account defines the token, and each holder's balance is a token account of its own. So the Solana version has more accounts than the Solidity version has contracts, and the fund's balances are accounts the fund owns rather than rows in someone else's storage.

## Storage Is Paid for Once, When an Account Is Created

On an EVM chain, every write to a new storage slot costs gas, paid by whoever sends the transaction, and each write after that costs gas again. On Solana, an account holds a deposit of SOL in proportion to its size, called rent, paid once by whoever creates it and returned when the account is closed. Writing to an existing account costs only the transaction fee.

So the Solana version decides, for every account, who pays to create it. Maria pays for the `Fund` account, the share mint and the USDC vault in `initialize_fund`, and for each `AssetConfig` account and vault in `add_asset`. An investor pays for their own share token account in their first `deposit`. Whoever calls `collect_fees` pays for the manager's share token account if it does not exist yet. The program has no instruction handler that closes these accounts.

## A Transaction Lists Every Account It Will Touch

A Solidity function can read any storage slot of its own contract, and call any contract, while it runs. `deposit` loops over the `assets` array in storage and calls each token contract's `balanceOf` without the caller naming any of them.

A Solana transaction lists every account it will read or write before it runs. That list is what lets the network run transactions that touch different accounts at the same time. So the client passes `deposit` its fixed accounts by name, plus five accounts per asset in `remaining_accounts`, in index order: the asset's `AssetConfig` account, its vault, its mint, the router's rate account for it, and its price feed. `deposit` and `rebalance` refuse to run unless exactly five accounts per asset arrive (`IncompleteAssetAccounts`). Without that check, a caller could leave an asset out and understate the fund's net asset value. `withdraw` takes four accounts per asset in the same way.

Every listed address takes 32 bytes of the transaction. `deposit` lists 14 accounts plus 5 per asset, and `../anchor/README.md` covers which transaction format a basket of each size needs.

## Every Account a Caller Passes Is Checked

A Solidity function's caller supplies arguments, but not the contracts the function reads: the fund calls `swapRouter`, `usdc` and `pyth` at addresses fixed in its own code. On Solana, the caller supplies every account, including the fund's own data, so the program checks each one before trusting it. Account substitution, passing a look-alike account the attacker controls, is the attack this guards against, and it takes the place of reentrancy as the first thing to audit.

Anchor's account constraints make most of these checks declarations on the instruction handler's accounts struct. In `deposit`:

- The `Fund` account must be at the PDA its own `index` and `bump` derive, and the share mint at the PDA derived from the fund.
- The USDC mint must equal the fund's `usdc_mint` (`InvalidUsdcMint`), and the USDC vault must be the token account for that mint owned by the fund.
- The router program must equal the fund's `swap_router` (`InvalidSwapRouter`), the check the Solidity version gets from storing `swapRouter` itself.

`remaining_accounts` are not declared in the struct, so the handler checks them in code. `AssetConfig::load_checked` refuses an account the program does not own or whose data is not an `AssetConfig`. The handler then checks that the config's `fund` is this fund, that its `index` is the position it arrived in, and that the vault and mint are the ones the config records. `load_price` refuses a price account whose address is not the config's `price_feed` (`InvalidPriceFeed`). In `withdraw`, each account that will receive an asset must be owned by the withdrawing investor and hold that asset's mint (`InvalidRecipient`).

## A Signature Replaces an Allowance

An ERC-20 transfer out of someone else's balance needs an allowance. Alice calls `usdc.approve(fund, amount)` and then `fund.deposit(...)`, two transactions, and the fund calls `forceApprove` on the router before every swap so the router can pull the tokens.

On Solana, the account that owns a token account signs to move tokens out of it. Alice signs her `deposit` transaction, and the program passes her signature on when it calls the token program to move her USDC into the vault. That takes one transaction and no allowance.

A program has no private key, but it can sign for its own PDAs by presenting the PDA's seeds, which only the program that derived the PDA can do. The managed-fund program signs as the `Fund` PDA, with seeds `"fund"`, the index and the bump, whenever it moves tokens out of a vault, mints shares, or calls the router to swap. The router signs as its own `router_config` PDA to mint basket tokens and to pay USDC out of its treasury. Wherever the Solidity fund grants and resets an allowance around a call, the Solana program signs that call instead.

## Calls to Other Programs Name Their Accounts Too

`swapRouter.swapUsdcForAsset(asset, usdcIn, minOut)` passes three values and leaves the router to find every balance itself. Its Solana counterpart, a cross-program invocation of the router's `swap_usdc_for_asset`, passes eleven accounts: the fund as caller, the router's `router_config` account, the asset's rate account, both mints, the fund's two vaults, the router's USDC treasury, and the three programs involved. The rule from the transaction carries into the call: the called program can touch only accounts the caller hands it.

Anchor v2 adds a step the Solidity version never needs. A handler holds a borrow on the `Fund` account's data while it runs, and the runtime refuses a call that borrows an account the caller already holds. So `deposit`, `rebalance`, `collect_fees` and `withdraw` call `release_borrow()` before the calls the fund signs. The first three write the `Fund` account again afterwards, so they take the borrow back with `reacquire_borrow_mut()`.

## Reentrancy Guards Have No Counterpart

Every state-changing function in the Solidity fund carries OpenZeppelin's `nonReentrant` modifier, because a token or router it calls could call back into the fund before the first call finishes. The Solana runtime refuses a call into a program that is already running further up the call chain, unless a program is calling itself directly, so the Anchor program has no guard.

What carries over is the ordering: both versions update the recorded holdings before any token leaves the fund in `withdraw`, and both measure a swap's effect on the fund's own balances rather than trusting the number the router returns.

## Prices Arrive as Accounts Instead of Contract Calls

Both versions read Pyth, the same price feed network, and apply the same three checks: the price must be positive (`NegativePrice`), no more than 60 seconds old (`StalePriceFeed`), and have a confidence interval no wider than 1% of the price (`OracleConfidenceTooWide`).

How the price arrives differs. The Solidity fund calls the chain's Pyth contract with a price feed ID, `pyth.getPriceUnsafe(priceId)`, and the registry stores that ID. On Solana a price is an account, a `PriceUpdateV2` written by Pyth's receiver program, so the registry stores the price feed account's address and the client passes the account in. `load_price` checks the address and reads the price, confidence, exponent, publish time and posted slot at fixed byte offsets.

Two checks in `load_price` have no EVM counterpart:

- **Verification level.** A Pyth update on Solana records whether a quorum of Pyth's signers verified it, and `load_price` refuses anything less than full verification (`PriceNotFullyVerified`). Pyth's EVM contract verifies each update before it stores it, so the Solidity fund only ever reads verified prices.
- **Restart.** A Solana cluster can halt and restart, and after a restart the clock's timestamp trails real time, so a price posted just before the halt can still look fresh by seconds. `load_price` refuses a price posted at or before the last restart slot (`PricePredatesRestart`).

## Withdrawing Needs an Account for Each Token

An ERC-20 transfer to an address that has never held the token creates the balance entry as it goes, so the Solidity `withdraw` pays `msg.sender` directly. On Solana, tokens go into a token account, which has to exist first. `withdraw` creates the investor's USDC token account if it is missing, but the investor must already hold a token account for every basket asset. The client adds instructions creating any missing ones to the same transaction as `withdraw`, so the investor still signs once.

## Upgrades Use the Program's Upgrade Authority

The Solidity contracts here are not upgradeable. An EVM app that wants upgrades deploys a proxy contract that delegates to an implementation contract, and has to keep the two contracts' storage layouts compatible. A Solana program is upgradeable by default: whoever holds its upgrade authority can deploy new code to the same program ID, and every fund's accounts stay where they are. A production deployment puts that authority under a multisig such as [Squads](https://squads.so/), or revokes it to make the program immutable.

## Errors and Events

Most custom errors carry over by name. The differences come from the account model:

- `NotManager` becomes Anchor's address constraint on the `manager` signer, which fails with Anchor's own constraint error.
- `AssetNotApproved` becomes the runtime's `UninitializedAccount` error, because the token's `ApprovedAsset` account does not exist.
- `IndexTaken` and `DuplicateAsset` become an account creation failing, because the account already exists.
- `SameAsset` is `SameMint`, since on Solana a token is identified by its mint.
- `InvalidAssetIndex` becomes `InvalidAssetAccount`, which also covers every substituted asset account.
- Errors about accounts (`IncompleteAssetAccounts`, `InvalidSwapRouter`, `InvalidUsdcMint`, `InvalidPriceFeed`, `InvalidRecipient`, `InvalidRegistry`) have no Solidity counterpart, because a Solidity caller cannot pass those things in.

The Solidity fund emits an event from each function (`Deposited`, `Rebalanced`, `FeesCollected` and the rest) for indexers to follow. The Anchor program emits none. An indexer following it reads the accounts each transaction changed, which carry the same information. A port that wants events can add Anchor's `emit!` or `emit_cpi!` to each instruction handler.

## The Tests Port One to One

Each Solidity test that has a Solana counterpart shares its name with it in `../anchor/programs/managed-fund/tests/managed_fund.rs`, and asserts the same amounts. The tools map closely. forge-std's `vm.warp` moves the clock and LiteSVM sets the clock sysvar. forge-std's `vm.prank` makes the next call come from Alice, and a LiteSVM test has Alice sign the transaction. Pyth's `MockPyth` contract stands in for the Pyth contract, and the Solana tests write `PriceUpdateV2` accounts directly.

Some tests exist on one side only:

- **Solana only, because only a Solana caller supplies accounts:** `test_deposit_rejects_incomplete_assets`, `test_rebalance_rejects_incomplete_assets` and `test_deposit_rejects_unregistered_router`.
- **Solana only, because the checks have no EVM counterpart:** `test_deposit_rejects_price_from_before_restart` and `test_partially_verified_price_rejected`.
- **Solidity only, because the Solidity version checks these in code:** `test_initialize_rejects_reused_index`, `test_add_asset_rejects_duplicate` and `test_add_asset_rejects_non_manager`.
- **Solidity only:** `test_stale_price_rejected` checks that a price 61 seconds old stops a deposit while a withdrawal still pays out, and `test_deposit_rejects_minimum_shares` checks the investor's share floor.

## Porting an EVM Contract, Step by Step

The same steps apply to any contract moving from an EVM chain:

- List every storage variable and mapping, and decide which account each one lives in. Group fields that every call writes together into one account, as `asset_holdings` sits in `Fund`.
- Give each account its seeds. A mapping entry becomes an account at a PDA whose seeds are the mapping's key. A factory's index becomes a seed.
- Decide who pays the rent for each account, and whether anything closes it.
- Replace every token balance the contract holds with a token account the program's PDA owns, and every allowance with a signature: the user's for their own tokens, and the PDA's seeds for the program's.
- Write down every account each instruction handler receives, and the check that makes each one trustworthy: its seeds, its owner, or an address stored in an account already checked.
- Move every loop over storage into a list of accounts the client passes, and check that the list is complete.
- Port the tests with the same amounts, then add a test for every account a caller could substitute.
