# Managed Fund (Solidity)

The managed fund example written as Ethereum contracts, so a developer who knows Solidity can compare it with the Solana programs beside it, part by part. The contracts run on any EVM chain: Ethereum, its layer 2 networks, and Monad. [MIGRATING-TO-SOLANA.md](./MIGRATING-TO-SOLANA.md) takes this version and shows what each part becomes in the Anchor program in [`../anchor`](../anchor/).

Both versions do the same thing, with the same participants and the same numbers. Investors deposit [USDC](https://www.investopedia.com/terms/u/usd-coin-usdc.asp) and receive shares in a fund that holds a basket of assets. A manager chooses assets a curator has approved and sets their target weights. Each deposit is swapped into the basket at those weights in the same transaction. Anyone can rebalance the fund once prices push it off target, and the manager earns an annual fee paid in new shares. Investors withdraw their slice of every holding, in kind. [`../anchor/README.md`](../anchor/README.md) explains the financial concepts (net asset value, shares, the fee, weights, slippage bounded by the oracle, in-kind withdrawal), and they are not repeated here.

The example basket is **TSLAx** (Tesla) and **NVDAx** (NVIDIA), [xStocks](https://backed.fi/xstocks) issued by Backed Finance. In tests they are mock tokens.

## Contracts

- **`AssetRegistry`** (`contracts/AssetRegistry.sol`): the curator's list of approved tokens. Victor, the curator, deploys it and is the only account that can call `approveAsset(token, priceId)`, which binds a token to its official Pyth price feed ID. A fund can hold only tokens with an entry here, and takes each token's price feed ID from here, never from its manager.
- **`FundFactory`** (`contracts/FundFactory.sol`): `createFund(index, ...)` deploys one `ManagedFund` contract per fund with CREATE2, salted with a caller-chosen index, and records it in `fundAt`, so each index is used once. The caller becomes the fund's manager.
- **`ManagedFund`** (`contracts/ManagedFund.sol`): the fund, and also its share token. It inherits OpenZeppelin's `ERC20`, so an investor's shares are an entry in the fund contract's own balance mapping. Its functions are `addAsset`, `setWeight`, `deposit`, `withdraw`, `collectFees` and `rebalance`.
- **`Valuation`** (`contracts/Valuation.sol`): converts between token amounts and USDC amounts at a Pyth price, rounding in a stated direction for each use.
- **`ISwapRouter`** (`contracts/ISwapRouter.sol`): the swap interface the fund trades through.
- **`MockSwapRouter`** and **`MockToken`** (`contracts/mocks/`): test-only. The router stores a USDC price per whole token, is the minter of every basket token, and mints or burns to simulate a swap. In production the router would be an adapter in front of a DEX aggregator.

## How the Fund Holds Its State

Everything a fund records lives in its own contract:

- **Set at deployment, stored in the contract's code:** `index`, `manager`, `registry`, `pyth`, `usdc`, `usdcDecimals`, `swapRouter`, `feeBps`, `maxSlippageBps` and `rebalanceThresholdBps`. These are Solidity `immutable` values, so no function can change them.
- **In the contract's storage:** `usdcHoldings`, `lastFeeAccrualTimestamp`, `totalWeightBps`, the `assets` array, the `isAsset` mapping that refuses a token added twice, and the share token's balances and total supply. The `assets` array holds one `Asset` struct per token: the token, its decimals, its price feed ID, its target weight and its recorded holdings.
- **In other contracts' storage:** the tokens the fund owns. The fund's USDC, TSLAx and NVDAx are entries for the fund's address in each token contract's balance mapping.

The fund values itself from `usdcHoldings` and each asset's `holdings`, never from `balanceOf`. Deposits, swaps and withdrawals update those records with what each transfer actually moved, measured on the fund's balances before and after. Tokens sent straight to the fund's address change a balance and nothing the fund reads, so they cannot inflate the share price, are never paid out, and are never traded.

## The Fund's Life

- **Victor approves assets.** He deploys `AssetRegistry`, pointing it at the chain's Pyth contract, and calls `approveAsset` for TSLAx and NVDAx with their price feed IDs.
- **Maria creates the fund.** `factory.createFund(0, registry, usdc, router, 100, 100, 200)` deploys fund 0 with a 1% annual fee, a 1% slippage tolerance and a two-point rebalance threshold. The constructor refuses a fee above `MAX_FEE_BPS` (10%), a slippage tolerance above `MAX_SLIPPAGE_BPS` (10%), and a threshold outside 100 to 2,000 basis points.
- **Maria adds assets.** `addAsset(tsla, 4_000)` and `addAsset(nvda, 6_000)`. Each copies the token's price feed ID from the registry and fails with `AssetNotApproved` if there is none, `DuplicateAsset` if the token is already held, `WeightOverflow` if the weights would pass 10,000, or `TooManyAssets` past `MAX_ASSETS` (16).
- **Alice deposits.** She approves the fund to pull 900 USDC and calls `deposit(900_000_000, 1)`. The fund values every asset at its Pyth price, mints shares at net asset value (one per USDC minor unit for the first deposit), and swaps 360 USDC into 1.44 TSLAx and 540 USDC into 3 NVDAx through the router. Each swap must return at least the oracle amount less the slippage tolerance.
- **Anyone rebalances.** NVDAx rises from $180 to $200, so NVDAx is now 62.5% of the fund. `rebalance(1, 0)` sells the $24 of NVDAx above its target and buys TSLAx with what the sale brought in. The fund sizes the trade, so the caller only names the pair.
- **Bob deposits.** His 480 USDC buys 450 shares at the new net asset value of $960, the same price per share Alice's holding is now worth.
- **The manager is paid.** A year later anyone may call `collectFees()`, which mints 1% of the share supply to Maria.
- **Alice withdraws in kind.** `withdraw(900_000_000, 0)` burns her shares and sends her the same fraction of the fund's recorded USDC and of every asset. It reads no price, so it goes through even when prices are stale or uncertain.

## Prices

Prices come from the chain's Pyth contract, by price feed ID. `deposit` and `rebalance` refuse a price that is zero or negative (`NegativePrice`), more than 60 seconds old (`StalePriceFeed`), or whose confidence interval is wider than 1% of the price (`OracleConfidenceTooWide`). Pyth price updates are pushed to its contract by whoever needs them, so a caller whose price is older than 60 seconds calls Pyth's `updatePriceFeeds` first. Each price carries its own exponent (Pyth's US equity price feeds use -5, its crypto price feeds -8), and `Valuation` scales by it and by each token's decimals rather than assuming either.

## Setup and Testing

Install [Node.js](https://nodejs.org) 22 or later and [pnpm](https://pnpm.io), then from this directory:

```bash
pnpm install
```

```bash
pnpm test
```

`pnpm test` compiles the contracts and runs `test/ManagedFund.t.sol` with Hardhat. The tests are written in Solidity with [forge-std](https://github.com/foundry-rs/forge-std), so they also read the way a Foundry project's do. The compiler is the `solc` npm package, named in `hardhat.config.ts`, so the build downloads nothing beyond `pnpm install`.

The tests are the Solana program's tests, scenario for scenario and number for number: the deposits, the rebalance, the fee, the withdrawals, the donation attack, the rounding cases and the price checks. Each test that has a Solana counterpart shares its name with it in `../anchor/programs/managed-fund/tests/managed_fund.rs`. [MIGRATING-TO-SOLANA.md](./MIGRATING-TO-SOLANA.md) lists the tests that exist on only one side, and why.
