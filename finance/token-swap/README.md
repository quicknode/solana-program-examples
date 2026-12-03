# Token Swap (AMM)

A Constant Product [Automated Market Maker (AMM)](https://www.investopedia.com/terms/a/automated-market-maker-amm.asp) in [Anchor](https://solana.com/docs/terminology#anchor) - the model popularized by Uniswap V2.

The pool keeps `x * y = K` invariant: if `x` is the reserve of token A and `y` is the reserve of token B, then `x * y` stays constant for a given [liquidity](https://www.investopedia.com/terms/l/liquidity.asp) quantity.

## What this example includes

- A singleton `Config` [PDA](https://solana.com/docs/terminology#program-derived-address-pda) at seeds `[b"config"]` holding the trading-fee bps, admin-share bps, and admin authority.
- A unique pool PDA per `(config, mint_a, mint_b)`, with `mint_a < mint_b` for canonical addressing.
- A pool opens with its creator's deposit: `initialize_pool` takes `amount_a` and `amount_b`, moves them into the reserves, creating them unless someone already has, and mints the creator's LP tokens, so the pool's first price is set by whoever created it, in the transaction that created it. A pool never exists with an empty reserve.
- LP positions tracked as SPL tokens via a per-pool `liquidity_provider_mint`, so they're composable with any wallet or downstream [program](https://solana.com/docs/terminology#program).
- Deposits clamped to the current pool ratio (the clamp Uniswap V2's router applies), with caller amounts treated as upper bounds on what is spent, quoted at the pool's ratio, and all ratio math done in `u128` with checked arithmetic.
- Constant-product (`x * y = k`) swaps with a trading fee split between LPs and the admin, configured by `Config.fee` and `Config.admin_share_bps`.
- Admin program fees accrued onchain as virtual claims on the pool reserves, swept on demand by `claim_admin_fees`.
- Withdrawals proportional to LP-token share of the **effective reserves** (raw reserve minus admin's owed slice), so the admin's accrued fees don't dilute exiting LPs.
- **Caller-supplied [slippage](https://www.investopedia.com/terms/s/slippage.asp) floors on every state-changing [instruction](https://solana.com/docs/terminology#instruction):** swaps revert with `SlippageExceeded` if the output falls below `min_output_amount`, deposits revert with `DepositBelowMinimum` if the LP mint amount falls below `minimum_lp_tokens_out` (which bounds the price when both deposit amounts are quoted at the pool's ratio), withdrawals revert with `WithdrawalBelowMinimum` if either side falls below its floor.
- **Defence-in-depth invariant check:** every swap re-verifies `effective_pool_a * effective_pool_b` doesn't decrease after the transfers, so a bug in the curve math fails the transaction instead of silently giving the trader too much.
- All financial math in `u128` with checked arithmetic, matching how production Solana AMMs (Orca, Raydium, Meteora, Saber) do it.
- Anchor 2.0.0-rc.4 Rust [program](https://solana.com/docs/terminology#program) with LiteSVM integration tests.

## Why a CPAMM

Other bonding-curve designs exist:

- **Constant Sum AMM (CSAMM):** `x + y = K`. Constant price but reserves can be drained.
- **Curve Stableswap:** a mix of CSAMM and CPAMM, tuned for like-priced assets.
- **Uniswap V3 Concentrated Liquidity AMM (CLAMM):** splits the curve into buckets; LPs supply liquidity to specific price ranges.
- **Trader Joe CLAMM:** like Uniswap V3, but each bucket is a CSAMM.

A CPAMM is the simplest and the cheapest to keep in [account](https://solana.com/docs/terminology#account) state - one pool, one [mint](https://solana.com/docs/terminology#token-mint), easy to reason about. That's what this example implements.

## Design

Requirements:

- **Fee distribution.** Every pool charges a trading fee, paid in the traded token, that rewards [liquidity providers (LPs)](https://www.investopedia.com/terms/l/liquidity-provider.asp). To stay consistent across pools, the fee is shared.
- **Single pool per asset pair.** Avoids liquidity fragmentation. Without a single canonical pool per pair, a [decentralised exchange (DEX)](https://www.investopedia.com/terms/d/decentralized-exchange-dex.asp) would fragment volume across multiple pools, widening spreads - the same problem that motivated the shift away from [order books](https://www.investopedia.com/terms/o/order-book.asp) onchain.
- **LP accounting.** The program tracks each LP's deposits.

Implementation choices:

- **Singleton config.** A single `Config` account stores the shared trading-fee config and admin. It is a global singleton: one per deployed program, derived at the fixed seed `[b"config"]`. This matches how real DEXs are deployed in practice (Phoenix, Raydium, etc. ship one program per market/AMM), and keeps the example simpler than parameterising the config by an id.
- **Unique pools.** Each pool is a PDA seeded from the `Config`, `mint_a`, and `mint_b` (in that order, with `mint_a < mint_b`).
- **LP accounting via tokens.** LP positions are tracked as tokens (the `liquidity_provider_mint`), so they're composable with any wallet or downstream program.

## Onchain-design principles applied here

- **Store keys in the account.** Even for PDAs, storing the parent keys in the account state makes lookups easier (you can rebuild the PDA without consulting external data) and works well with Anchor's `address` constraint on the sibling field.
- **Keep seeds simple.** Start with the parent's seeds, then the current object's identifiers in alphabetical order. For the pool, that means `[config, mint_a, mint_b]`.
- **Keep instruction scope small.** Smaller instructions touch fewer accounts, leaving room in the transaction and improving composability and security.

## File structure

```text
programs/token-swap/src/
├── constants.rs
├── errors.rs
├── instructions
│   ├── claim_admin_fees.rs
│   ├── initialize_config.rs
│   ├── initialize_pool.rs
│   ├── deposit_liquidity.rs
│   ├── mod.rs
│   ├── swap_tokens.rs
│   └── withdraw_liquidity.rs
├── lib.rs
└── state/
    ├── config.rs
    ├── mod.rs
    └── pool_config.rs
```

## State

### `Config`

Shared configuration for the AMM. **Singleton** - one per deployed program, at PDA seeds `[b"config"]`.

- `admin: Pubkey` - the admin authority. Only this address can call `claim_admin_fees`.
- `fee: u16` - total trading fee in [basis points (bps)](https://www.investopedia.com/terms/b/basispoint.asp) (must be < 10000). Split between LPs and the admin according to `admin_share_bps`.
- `admin_share_bps: u16` - fraction of the trading fee that goes to the admin, in basis points (must be < 10000). The remainder goes to LPs. Modelled on Uniswap V2 / Raydium: the AMM operator takes a slice of every fee, LPs keep the rest.

### `PoolConfig`

Per-pool configuration / identity record. Identifies a single pool by which `Config` it belongs to and which two mints it trades, and tracks the admin's accumulated trading-fee claim for each side. The actual pool reserves live in separate token accounts (`pool_a`, `pool_b`) owned by the `PoolConfig` account itself - they are *not* stored here. `PoolConfig` is also the LP mint's mint authority, and it signs the transfers out of the reserves and the LP mint/burn CPIs with its own seeds, the way the escrow example's `offer` account signs for its vault.

- `config: Pubkey` - the parent `Config` account.
- `mint_a: Pubkey` - mint of token A.
- `mint_b: Pubkey` - mint of token B.
- `admin_fees_owed_a: u64` - admin's accumulated fee claim on token A, in minor units. Sits physically in `pool_a` but is excluded from the LP curve and from LP-withdrawable amounts. Swept by `claim_admin_fees`.
- `admin_fees_owed_b: u64` - same for token B.

The admin's fees are tracked as *virtual* claims on the existing `pool_a` / `pool_b` reserves rather than as separate vaults. LP-facing math uses **effective reserves** = `pool_X.amount - admin_fees_owed_X` so the admin's owed slice doesn't grow LP [yield](https://www.investopedia.com/terms/y/yield.asp).

`PoolConfig` PDA seeds: `[config, mint_a, mint_b]` with `mint_a < mint_b`.

## Instruction handlers

### `initialize_config`

Initializes the singleton `Config` account with the supplied `admin`, `fee`, and `admin_share_bps`. The `Config` PDA is derived from the fixed seed `[b"config"]`, so this can only succeed once per deployed program. Enforces `fee < 10000` and `admin_share_bps < 10000`.

### `initialize_pool`

Initializes a `PoolConfig` account, an LP mint (`liquidity_provider_mint`) whose mint authority is `pool_config`, and the two pool reserve token accounts (`pool_a`, `pool_b`), the associated token accounts of `pool_config` (with `init_if_needed`, because anyone can work out their addresses and create them first; tokens already in them count toward the reserves), then takes the creator's first deposit: `amount_a` of token A and `amount_b` of token B move from the creator's token accounts into the reserves, and the creator's LP tokens are minted to their LP token account, which the handler also creates. Enforces `mint_a < mint_b` for canonical pool addressing.

- The first deposit sets the pool's price (the ratio of its reserves), so both amounts must be nonzero; a zero on either side fails with `EmptyInitialDeposit` and nothing is created. Taking the deposit in the same instruction means no pool ever exists empty, so nobody can set a pool's price for its creator by depositing first. `test_pool_creation_cannot_be_front_run` runs the attack: a deposit at a hostile ratio right after the pool opens is clamped to the creator's price, and a deposit against an empty reserve fails with `EmptyPoolReserve`.
- The creator is minted `sqrt(amount_a * amount_b) - MINIMUM_LIQUIDITY` LP tokens (`liquidity::initial_lp_amount`), computed with a `u128` integer-sqrt (Newton's method), no floats. If `sqrt(amount_a * amount_b)` is at or below `MINIMUM_LIQUIDITY`, the handler fails with `DepositTooSmall`, so the smallest pool that opens leaves its creator at least 1 LP token (`test_initialize_pool_rejects_sqrt_equal_to_floor` checks both sides of the boundary). The floor is never minted to anyone; from then on `deposit_liquidity` and `withdraw_liquidity` divide by `supply + MINIMUM_LIQUIDITY`, so its share of the reserves stays in the pool and no withdrawal can empty a reserve.
- The transfers and the LP mint are the same code `deposit_liquidity` ends with (`liquidity::deposit_and_mint_lp_tokens`); only the arithmetic that decides the amounts differs.

### `deposit_liquidity`

Transfers token A and token B from the depositor to the pool, then mints LP tokens to the depositor. `amount_a` and `amount_b` are **upper bounds** on what is spent, and a client should quote both at the pool's current ratio. The contract clamps both numbers down to the largest pair that lies on the current price line, then pulls exactly that pair. `minimum_lp_tokens_out` is the caller's **lower bound** on what they're willing to receive in LP tokens; the handler reverts with `DepositBelowMinimum` if the post-clamp LP mint amount falls below it. Pass `0` to opt out (any non-zero mint is acceptable).

- The pool already has a price, set by its creator in `initialize_pool`, so every deposit is clamped to the current pool ratio (the clamp Uniswap V2's router applies in `_addLiquidity`):
  1. Compute `amount_b_required = amount_a * effective_pool_b / effective_pool_a`.
  2. If `amount_b_required ≤ amount_b`, use `(amount_a, amount_b_required)` - the depositor offered enough B, so we take the full A and clamp B down.
  3. Otherwise, compute `amount_a_required = amount_b * effective_pool_a / effective_pool_b` and use `(amount_a_required, amount_b)` - B is the binding side, so we take the full B and clamp A down.
- The LP amount is `min(amount_a * total / effective_pool_a, amount_b * total / effective_pool_b)` with `total = liquidity_provider_mint.supply + MINIMUM_LIQUIDITY`: the unminted floor counts as supply, exactly as it does in `withdraw_liquidity`, so a deposit is minted the share of the pool it can later redeem. Counting the floor on both sides is also what makes the donation (inflation) attack cost the attacker: to round a later deposit down to zero LP tokens, the attacker has to donate at least `MINIMUM_LIQUIDITY + 1` times that deposit, and the floor keeps its share of the donation.
- All ratio math runs in `u128` with checked arithmetic. No floats are used for money; rounding is always toward the pool (the depositor never gets a sub-minor-unit advantage).
- The ratio is computed on the **effective reserves** (`pool_X.amount - admin_fees_owed_X`). The admin's owed slice isn't LP-claimable capital, so it doesn't shift the deposit ratio.
- If the clamp rounds one of the amounts down to zero (e.g. a depositor offering a sub-minor-unit fraction against a thick pool), the handler reverts with `DepositAmountTooSmall` rather than minting LP shares against a zero contribution.
- If either effective reserve is zero, the handler reverts with `EmptyPoolReserve` rather than let the depositor set the price. The state is not reachable (every pool opens with both reserves positive, a withdrawal leaves the floor's share behind, and a swap's output is always less than the reserve it comes from); the check is there so the ratio math never divides by zero if that ever stopped being true.
- If the computed LP-token amount falls below `minimum_lp_tokens_out`, the handler reverts with `DepositBelowMinimum`. This is the depositor's slippage guard for cases where the pool ratio shifted between offchain quote time and tx landing, and it works when both amounts were quoted at the current ratio: a shift makes the clamp use a smaller pair and the LP amount drops, so the deposit reverts once that falls below the floor (`test_quoted_deposit_reverts_when_the_pool_moves` in the Anchor copies, `quoted_deposit_reverts_when_the_pool_moves` in the Quasar copy).
- It does not guard a side passed well above its quote. A trade that sells that token into the pool before the deposit lands lowers the other reserve, so the side used in full mints *more* LP tokens and clears the minimum, while the clamp pulls the loose side up to the moved ratio. The depositor buys in at the moved price, so once trading restores the price their LP tokens redeem for less than they paid. In `test_loose_deposit_amount_is_spent_at_a_moved_price`, whose test pool charges a 5% fee, a deposit of 10 A with 100 B as its bound and a floor at the quoted 10 LP, against a 100:100 pool, is preceded by a sale of 200 B: it mints 28.999999 LP and pulls 86.516569 B instead of 10. Quoted at the ratio (10 A, 10 B), the same deposit reverts. The Quasar copy's `loose_deposit_amount_is_spent_at_a_moved_price` runs the same deposit against a pool charging 0.3%: it mints 29.939999 LP and pulls 89.790052 B. The amount a side is set above its quote is the price move accepted on that side, so set it to the quote plus your tolerance. Uniswap V2's router behaves the same way: its per-side minimums bound how far a side is scaled down, not a loose side being pulled up.

### `swap_tokens`

Swaps a fixed `input_amount` of one token for as much of the other as possible (subject to `min_output_amount`). The `input_is_token_a` flag selects the input side (`true` = trader sends token A and receives token B; `false` = the reverse).

- The total trading fee is taken off the input first: `fee_amount = input * fee / 10_000`, rounded up, so a fee that is not a whole number of minor units costs the trader one more unit rather than the pool one less. On 100 USDC at 30 bps the fee is exactly 300,000 minor units; on 1,000,001 minor units at 500 bps it is 50,000.05, charged as 50,001 (`test_swap_fee_rounds_up`).
- The fee is split between LPs and the admin:
  - `admin_portion = fee_amount * admin_share_bps / 10_000`, rounded up against the LPs (300,000 at 1667 bps is exactly 50,010; 25,000 is 4,167.5, owed as 4,168) - accumulates as a virtual claim on the input-side reserve (`admin_fees_owed_a` or `admin_fees_owed_b`). Not transferred immediately, swept later by `claim_admin_fees`. Saves a CPI per swap.
  - `lp_portion = fee_amount - admin_portion` - stays physically in the reserves and boosts LP yield ("less output for the same input").
- `taxed_input = input - fee_amount`, the trader's side after the rounded-up fee, is what enters the curve.
- The output is computed against the **effective reserves** (`pool_X.amount - admin_fees_owed_X`), so the admin's outstanding fees do not contribute to the price. The curve math runs in `u128` with checked arithmetic, multiplying before dividing to keep precision; floor rounding favours the pool (Uniswap V2 convention).
- The [price impact](https://www.investopedia.com/terms/p/price-impact.asp) of a swap - the difference between the quoted mid-price and the effective execution price - is determined by the size of the trade relative to the pool's effective reserves. Larger trades move the curve further, resulting in higher price impact.
- If `output < min_output_amount`, the handler reverts with `SlippageExceeded`. This is the trader's slippage guard for cases where the pool shifted between quote time and tx landing.
- After the transfers, the handler reloads the pool accounts and re-verifies that `effective_pool_a * effective_pool_b` is at least as high as before the trade. This is defence in depth: if the curve math were ever wrong in a way that gave the trader too much, the invariant check would fail and revert the trade. Reverts with `InvariantViolated`.

### `withdraw_liquidity`

Burns LP tokens and returns a proportional share of the **effective reserves** (`pool_X.amount - admin_fees_owed_X`) to the LP. The proportion is `amount / (liquidity_provider_mint.supply + MINIMUM_LIQUIDITY)`. The admin's owed slice physically remains in the vaults but is not distributed to exiting LPs - it's claimed separately via `claim_admin_fees`. All math is `u128` with checked arithmetic, multiplying before dividing; floor rounding leaves sub-minor-unit dust with the pool (grows LP value for everyone still in).

- `minimum_token_a_out` and `minimum_token_b_out` are the LP's per-side slippage floors. If either computed amount falls below its floor, the handler reverts with `WithdrawalBelowMinimum` *before* any tokens move. Pass `0` on either side to opt out. This protects LPs from withdrawing during a pool imbalance (e.g. a large swap landed just before this tx and skewed the mix).

### `claim_admin_fees`

Lets the address stored in `Config.admin` sweep their accumulated trading-fee claim out of a pool. Transfers `admin_fees_owed_a` from `pool_a` to the admin's token-A account and `admin_fees_owed_b` from `pool_b` to the admin's token-B account, signed by `pool_config`. Then resets both accumulators to zero.

- Authorisation: enforced by Anchor's `address = config.admin` constraint on `admin` plus the `Signer` constraint on the same field. Calls from any other signer are rejected.
- The admin's token accounts (`admin_token_a`, `admin_token_b`) must already exist - this handler doesn't auto-create them (keeps the example small).
- Idempotent: calling again with the accumulators at zero is a successful no-op (transfers are skipped when owed = 0).

## Program flow: Alice, Bob, Carol, and Dave

A worked example, end to end, using this program. The example uses three tokens:

- **NVDAx** - an NVIDIA share (xStock), priced at ~5 USDC offchain.
- **TSLAx** - a Tesla share (xStock), priced at ~180 USDC offchain.
- **USDC** - a USD-pegged [stablecoin](https://www.investopedia.com/terms/s/stablecoin.asp) used as the quote currency in both pools.

**Cast:**

- **Alice** - AMM operator. Deploys and runs the exchange. Earns a slice of every trading fee via the admin fee mechanism; also earns LP [yield](https://www.investopedia.com/terms/y/yield.asp) on her own initial deposits. Wants real usage so fee income compounds. She calls `initialize_config` to fix the trading fee at 0.3% and sets `admin_share_bps = 1667` so she earns ~1/6 of every trading fee (LPs keep the other ~5/6). She opens both the NVDAx/USDC pool and the TSLAx/USDC pool herself, each with her own first deposit (paying the withheld `MINIMUM_LIQUIDITY`), so users have something to trade from the moment each pool exists.
- **Bob** - yield farmer / [liquidity provider](https://www.investopedia.com/terms/l/liquidity-provider.asp). Has idle capital (NVDAx and USDC) earning nothing. Wants to earn [passive income](https://www.investopedia.com/terms/p/passiveincome.asp) from the swap fees the pool collects, without actively trading.
- **Carol** - retail trader. Holds USDC and has a bullish [thesis](https://www.investopedia.com/terms/i/investmentthesis.asp) on NVIDIA: she believes NVDAx will appreciate. She wants to swap USDC for NVDAx quickly, without a centralised exchange account. She also later buys TSLAx on the TSLAx/USDC pool.
- **Dave** - [arbitrageur](https://www.investopedia.com/terms/a/arbitrage.asp). Profits by trading the gap between the pool's mid-price and the offchain market price. Side effect: his trades drag the pool price back toward fair value.

### Step 1 - Alice creates the `Config`

The singleton `Config` account is set once per deployed program. Every pool inherits its `fee` and `admin_share_bps`.

- **Handler:** `initialize_config`
- **Accounts (`InitializeConfigAccounts`):**
  - `config` (PDA, created) - seeds `[b"config"]`; stores `admin`, `fee`, `admin_share_bps`, `bump`
  - `admin` = Alice
  - `payer` = Alice
  - `system_program`
- **Args:** `fee = 30` (0.3%), `admin_share_bps = 1667` (Uniswap V2's classic 1/6 default - Alice keeps 1/6 of the trading fee; LPs keep 5/6)

`Config` exists. No pools yet, no liquidity yet.

### Step 2 - Alice creates the NVDAx/USDC pool with its first deposit

Alice picks a 1:5 ratio so the NVDAx/USDC pool launches at ~5 USDC per NVDAx. She opens the pool with **20 NVDAx and 100 USDC**; the pool is created, funded and priced in this one instruction.

- **Handler:** `initialize_pool`
- **Accounts (`InitializePoolAccounts`):**
  - `config` - Alice's `Config`
  - `pool_config` (PDA, created) - seeds `[config, mint_a, mint_b]`; stores `config`, `mint_a`, `mint_b`, `bump`; owns the reserves and signs for them
  - `liquidity_provider_mint` (created) - the LP-token mint, authority = `pool_config`
  - `mint_a` = NVDAx mint, `mint_b` = USDC mint (with `mint_a < mint_b`)
  - `pool_a`, `pool_b` (created, ATAs owned by `pool_config`) - the NVDAx and USDC reserves
  - `creator` = Alice (signer)
  - `creator_token_a` - Alice's NVDAx ATA, `creator_token_b` - Alice's USDC ATA
  - `liquidity_provider_token` - Alice's LP-token ATA (created)
  - `payer` = Alice
  - token, ATA, system programs
- **Args:** `amount_a = 20`, `amount_b = 100`

Math:

- 20 NVDAx move from Alice's NVDAx account into `pool_a`, and 100 USDC from her USDC account into `pool_b`.
- LP tokens minted to Alice: `sqrt(20 × 100) = sqrt(2000) ≈ 44.72`, minus the withheld `MINIMUM_LIQUIDITY = 100` floor (minor units - negligible at major-unit scale).
- Alice receives ~44.72 LP tokens. The 100 minor-unit floor is never minted to anyone; its share of the reserves stays in the pool. Alice pays that cost as the price of opening the pool.

NVDAx/USDC pool state: **20 NVDAx, 100 USDC**. Mid-price = 5. Alice owns 100% of withdrawable LP supply on this pool. Trading can start.

### Step 2b - Alice creates the TSLAx/USDC pool with its first deposit

Alice immediately opens a second pool for TSLAx (Tesla xStock, ~180 USDC each) with **1 TSLAx and 180 USDC**, a 1:180 ratio matching the offchain price. The handler and account shape are identical to Step 2; only the mints and amounts differ.

- **Handler:** `initialize_pool`
- **Accounts (`InitializePoolAccounts`):**
  - `config` - Alice's `Config` (same singleton)
  - `pool_config` (PDA, created) - seeds `[config, mint_a, mint_b]`; stores `config`, `mint_a` = TSLAx mint, `mint_b` = USDC mint, `bump`; owns this pool's reserves and signs for them
  - `liquidity_provider_mint` (created) - a separate LP-token mint for this pool, authority = `pool_config`
  - `mint_a` = TSLAx mint, `mint_b` = USDC mint (with `mint_a < mint_b`)
  - `pool_a`, `pool_b` (created, ATAs owned by `pool_config`) - the TSLAx and USDC reserves
  - `creator` = Alice (signer)
  - `creator_token_a` - Alice's TSLAx ATA, `creator_token_b` - Alice's USDC ATA
  - `liquidity_provider_token` - Alice's LP-token ATA for this pool (created)
  - `payer` = Alice
  - token, ATA, system programs
- **Args:** `amount_a = 1`, `amount_b = 180`

LP tokens minted to Alice: `sqrt(1 × 180) ≈ 13.41`, minus the withheld `MINIMUM_LIQUIDITY` floor.

TSLAx/USDC pool state: **1 TSLAx, 180 USDC**. Mid-price = 180. Alice owns 100% of withdrawable LP supply on this pool.

### Step 3 - Bob adds liquidity

At the current 1:5 ratio, Bob deposits **100 NVDAx and 500 USDC**.

- **Handler:** `deposit_liquidity`
- **Accounts (`DepositLiquidityAccounts`):**
  - `pool_config`, `liquidity_provider_mint`
  - `depositor` = Bob (signer)
  - `mint_a`, `mint_b`
  - `pool_a`, `pool_b` (the pool's reserves)
  - `liquidity_provider_token` - Bob's LP-token ATA (created)
  - `token_a` - Bob's NVDAx ATA, `token_b` - Bob's USDC ATA
  - `payer` = Bob
  - token, ATA, system programs
- **Args:** `amount_a = 100`, `amount_b = 500`, `minimum_lp_tokens_out = 223_000_000` (Bob quoted ~223.6 LP offchain and is unwilling to accept less than ~223.0 if the pool shifts before his tx lands; units here are LP minor units at the LP mint's decimals)

Math: subsequent deposits get `min(amount_a / pool_a, amount_b / pool_b) × (current_lp_supply + MINIMUM_LIQUIDITY) = min(100/20, 500/100) × 44.72 ≈ 223.6` LP tokens (the 100 minor-unit floor is too small to show at this precision).

NVDAx/USDC pool state: **120 NVDAx, 600 USDC**. LP supply ~268.32. Bob owns ~83%, Alice ~17%.

### Step 4 - Carol buys NVDAx with USDC

- **Handler:** `swap_tokens`
- **Accounts (`SwapTokensAccounts`):**
  - `config` - for the fee
  - `pool_config`
  - `trader` = Carol (signer)
  - `mint_a`, `mint_b`
  - `pool_a`, `pool_b` (the pool's reserves)
  - `token_a` - Carol's NVDAx ATA (created if missing), `token_b` - Carol's USDC ATA
  - `payer` = Carol
  - token, ATA, system programs
- **Args:** `input_is_token_a = false` (input is token B = USDC), `input_amount = 11`, `min_output_amount = 1.9`

Math (constant product, 0.3% fee from `Config.fee`, fee split per `Config.admin_share_bps`):

- Total fee on the input: `11 × 0.003 = 0.033 USDC`.
- Fee split:
  - Admin slice (`admin_share_bps = 1667`): `0.033 × 0.1667 ≈ 0.0055 USDC` - added to `admin_fees_owed_b`. In minor units that is `33,000 × 1667 / 10,000 = 5,501.1`, owed as 5,502: the admin's slice rounds up against the LPs.
  - LP slice: `0.033 − 0.0055 ≈ 0.0275 USDC` - stays in the reserves, boosts LP yield.
- Input into the curve: `11 − 0.033 = 10.967 USDC`.
- Effective reserves before the trade: `effective_pool_a = 120`, `effective_pool_b = 600` (admin owes nothing yet).
- New effective B: `600 + 10.967 = 610.967` (raw `pool_b.amount` is `611`, minus the new admin slice `0.0055`).
- New effective A: `(120 × 600) / 610.967 ≈ 117.844`.
- NVDAx out: `120 − 117.844 ≈ 2.156`.

Carol gets ~2.156 NVDAx. Effective price ~5.10 USDC/NVDAx - worse than mid-price because of the fee plus her own price impact.

NVDAx/USDC pool state: **117.844 NVDAx, 611 USDC raw** (`admin_fees_owed_a = 0`, `admin_fees_owed_b ≈ 0.0055`). Mid-price on the effective reserves drifted up to ~5.18.

### Step 5 - Dave arbitrages the NVDAx/USDC pool

NVDAx still trades at 5.00 offchain; the NVDAx/USDC pool now says 5.18. There's a profitable trade: buy NVDAx offchain at 5.00, sell it into the pool at ~5.18. Dave does it.

- **Handler:** `swap_tokens`
- **Accounts:** same shape as Step 4, `trader` = Dave
- **Args:** `input_is_token_a = true` (input is token A = NVDAx), `input_amount = 2.15`, `min_output_amount = 10.5`

Math:

- Total fee on the input: `2.15 × 0.003 ≈ 0.00645 NVDAx`.
- Fee split:
  - Admin slice: `0.00645 × 0.1667 ≈ 0.001075 NVDAx` - added to `admin_fees_owed_a`.
  - LP slice: `≈ 0.005375 NVDAx` - stays in the reserves.
- Input into the curve: `2.15 − 0.00645 ≈ 2.14355 NVDAx`.
- Effective reserves before the trade: `effective_pool_a = 117.844` (no A-side admin claim yet), `effective_pool_b ≈ 611 − 0.0055 ≈ 610.9945`.
- New effective A: `117.844 + 2.14355 ≈ 119.9876`.
- New effective B: `(117.844 × 610.9945) / 119.9876 ≈ 600.07`.
- USDC out: `610.9945 − 600.07 ≈ 10.92`.

Dave paid ~10.75 USDC offchain for 2.15 NVDAx, sold into the pool for ~10.92 USDC. Profit ~0.17 USDC, minus transaction fees.

NVDAx/USDC pool state: **119.987 NVDAx, 600.07 USDC raw**, with `admin_fees_owed_a ≈ 0.001075` and `admin_fees_owed_b ≈ 0.0055`. Mid-price on the effective reserves back to ~5.00 - *because* that's the price at which Dave's profit hit zero and he stopped.

### Step 6 - Carol buys TSLAx with USDC

Separately, Carol decides to add TSLAx exposure on top of her NVDAx purchase. She swaps USDC for TSLAx on the TSLAx/USDC pool Alice created in Step 2b.

- **Handler:** `swap_tokens`
- **Accounts (`SwapTokensAccounts`):**
  - `config` - the same singleton `Config` (fee and admin_share_bps apply to all pools)
  - `pool_config` - the TSLAx/USDC `PoolConfig` PDA
  - `trader` = Carol (signer)
  - `mint_a` = TSLAx mint, `mint_b` = USDC mint
  - `pool_a`, `pool_b` - the TSLAx/USDC reserves (1 TSLAx, 180 USDC from Alice's opening deposit)
  - `token_a` - Carol's TSLAx ATA (created if missing), `token_b` - Carol's USDC ATA
  - `payer` = Carol
  - token, ATA, system programs
- **Args:** `input_is_token_a = false` (input is token B = USDC), `input_amount = 180`, `min_output_amount = 0.9`

Math (constant product, same 0.3% fee and 1667 bps admin share):

- Total fee on the input: `180 × 0.003 = 0.54 USDC`.
- Fee split:
  - Admin slice: `0.54 × 0.1667 ≈ 0.09 USDC` - added to `admin_fees_owed_b` on this pool.
  - LP slice: `0.54 − 0.09 ≈ 0.45 USDC` - stays in the TSLAx/USDC reserves.
- Input into the curve: `180 − 0.54 = 179.46 USDC`.
- Effective reserves before the trade: `effective_pool_a = 1 TSLAx`, `effective_pool_b = 180 USDC`.
- New effective B: `180 + 179.46 = 359.46` (raw `pool_b.amount` ≈ `360`, minus the new admin slice `≈ 0.09`).
- New effective A: `(1 × 180) / 359.46 ≈ 0.5008`.
- TSLAx out: `1 − 0.5008 ≈ 0.4992`.

Carol gets ~0.4992 TSLAx. The large price impact (~50% of the pool's TSLAx reserve) reflects the shallow pool depth at this early stage - in a real deployment, Alice would seed the pool with more liquidity to reduce price impact for traders of this size.

TSLAx/USDC pool state: **~0.5008 TSLAx, ~360 USDC raw** (`admin_fees_owed_b ≈ 0.09`). Mid-price on the effective reserves has roughly doubled to ~358 USDC per TSLAx, illustrating why deep liquidity matters for minimising price impact.

### Step 7 - Alice claims her admin fees

After trading activity on both pools, Alice sweeps her accumulated slice from the NVDAx/USDC pool.

- **Handler:** `claim_admin_fees`
- **Accounts (`ClaimAdminFeesAccounts`):**
  - `config` - Alice's `Config` (the `address = config.admin` constraint on `admin` enforces that only she can call this)
  - `pool_config`
  - `mint_a`, `mint_b`
  - `pool_a`, `pool_b` (the pool's reserves - the source of the transfers)
  - `admin` = Alice (signer)
  - `admin_token_a` - Alice's NVDAx ATA (must already exist)
  - `admin_token_b` - Alice's USDC ATA (must already exist)
  - `token_program`
- **Args:** none

She receives her accumulated `admin_fees_owed_a` of NVDAx and `admin_fees_owed_b` of USDC from the NVDAx/USDC pool. Both accumulators reset to zero on the same instruction. From this example's two swaps that's only `~0.001075 NVDAx` and `~0.0055 USDC` - small, because the fee is small and only two trades have happened, but real volume would compound it. She can call `claim_admin_fees` again against the TSLAx/USDC pool (same handler, different `pool_config`) to sweep her ~0.09 USDC slice from Carol's TSLAx trade.

NVDAx/USDC pool state: **119.986 NVDAx, 600.065 USDC raw**, with `admin_fees_owed_a = 0` and `admin_fees_owed_b = 0`.

### Step 8 - Bob withdraws

Later on, Bob exits.

- **Handler:** `withdraw_liquidity`
- **Accounts (`WithdrawLiquidityAccounts`):** same shape as deposit, `depositor` = Bob
- **Args:** `amount ≈ 223.6` (burn all his LP tokens); `minimum_token_a_out` and `minimum_token_b_out` set to his quoted-out amounts minus a small tolerance, so a sandwich swap before his tx lands can't drain one side below his floor without reverting his exit

He receives his proportional share of the **effective reserves** (`pool_X.amount - admin_fees_owed_X`), so Alice's accumulated slice doesn't dilute his withdrawal. Because the effective reserves grew faster than LP supply (LP supply only changes on deposits and withdrawals; the LP slice of every fee accrues into the effective reserves), he gets back slightly more NVDAx and slightly more USDC than he put in. The difference is his fee income.

### Recap

- **Alice** calls `initialize_config` → `initialize_pool` (NVDAx/USDC, with her 20 NVDAx and 100 USDC) → `initialize_pool` (TSLAx/USDC, with her 1 TSLAx and 180 USDC) (admin, pool creator, first LP on both pools)
- **Bob** calls `deposit_liquidity` on NVDAx/USDC (LP / yield farmer)
- **Carol** calls `swap_tokens` with `input_is_token_a = false` on NVDAx/USDC (buys NVDAx with USDC), then calls `swap_tokens` with `input_is_token_a = false` on TSLAx/USDC (buys TSLAx with USDC)
- **Dave** calls `swap_tokens` with `input_is_token_a = true` on NVDAx/USDC (arbitrageur, restores the mid-price to ~5.00)
- **Alice** calls `claim_admin_fees` on NVDAx/USDC, then `claim_admin_fees` on TSLAx/USDC (sweeps her accumulated fee slices from both pools)
- **Bob** later calls `withdraw_liquidity` on NVDAx/USDC (exits with his fee income)

What makes this work: `x × y = K` on the effective reserves keeps the pool solvent on every swap without anyone quoting prices. LPs are paid in growing effective reserves (their share of the fee, parameterised by `Config.fee` and `Config.admin_share_bps`); the admin earns the other share, accumulated lazily and swept on demand; profit-chasing arbitrageurs incidentally keep the mid-price honest; traders get instant fills against a passive counterparty (the pool). The same `initialize_pool` handler and the same `swap_tokens` handler work identically for both the NVDAx/USDC and TSLAx/USDC pools - only the mint accounts and amounts differ.

## Tests

Run `cargo test` from the `anchor/` directory (or `anchor test`, which `Anchor.toml` wires to the same command). Tests are Rust + LiteSVM, in `programs/token-swap/tests/`.

[`kani-proofs/`](kani-proofs/) model-checks the swap arithmetic over bounded inputs. [`anchor/lean-proofs/`](anchor/lean-proofs/) proves, for the Anchor v2 version, in Lean 4 and for every `u64` amount, that the fee split and the integer square root are exact, that a swap never decreases `k`, that every pool a sequence of handler calls can reach stays valid, and that depositing then withdrawing never profits.
