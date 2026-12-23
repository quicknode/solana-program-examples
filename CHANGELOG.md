# Changelog

All notable changes to this repository are documented here.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/).

## [2026-12-23] - transfer-cost: the hook checks the fee token is wrapped SOL

- The Anchor v2 and Anchor v1 transfer-cost hooks require `wsol_mint` to be the wrapped SOL address
  and refuse anything else with `FeeTokenIsNotWrappedSol` (6004). The Quasar version already did.
- During a Token Extensions transfer the fee token comes from a fixed list, so this is a second
  check, for a caller that reaches the hook some other way.
- The tests charge the fee in wrapped SOL, and a new test has Mallory name a token she created.

## [2026-12-23] - LiteSVM 0.18.5

- Every Anchor v2 and Anchor v1 project tests on LiteSVM 0.18.5, up from 0.18.2. It runs the same
  Agave 4.3.2 runtime, so the Solana CLI in CI stays at 4.3.2.
- From 0.18.3, LiteSVM rejects a write to an account the running program does not own.
- The root `Cargo.lock` drops entries for crates no project uses.

## [2026-12-23] - cross-program-invocation: hand does not write to the lever's account

- The Anchor v2 hand program loaded the lever's `power` account as a writable `BorshAccount`, which
  made it write to an account it does not own. LiteSVM 0.18.3 and later reject that write, which is
  what stopped the repo moving to LiteSVM 0.18.5. The hand program passes the account through as an
  `UncheckedAccount`, and the lever program checks it.

## [2026-12-23] - Anyone can create a market or pool

- order-book, options and prop-amm `initialize_market`, and perpetual-futures `initialize_pool`, are
  open to any wallet again. Each takes a number the creator picks (`market_id` or `pool_id`), and the
  market or pool address is derived from the tokens (and the price feed, for perpetual-futures), the
  creator's address and that number.
- A wallet that creates a market for a pair first does not take the address another creator's market
  will have, and one creator can run several markets for the same pair. The creator is the authority
  of their own market only.
- The upgrade authority requirement on these four instructions, the `program_data` account and the
  `NotUpgradeAuthority` error are removed. The single config accounts in other programs still
  require the upgrade authority.
- Applies to the Anchor v2, Anchor v1 and Quasar versions. Market and pool accounts are 8 bytes
  larger and sit at different addresses than before.

## [2026-12-23] - Tool and test library updates

- Kani 0.69.0, up from 0.68.0.
- Lean 4.37.1, up from 4.36.0.
- Biome, husky, lint-staged, `package.json`, `pnpm-lock.yaml` and the TypeScript workflow are removed.
  They checked 13 JSON and script files in a Rust repo. The Anchor workflows no longer install
  Node or pnpm, and each `Anchor.toml` drops its `package_manager` line.
- The 54 `.prettierignore` files are removed. Nothing in the repo runs Prettier.
- Dependabot watches GitHub Actions only. Its Cargo entry covered the root workspace and none of
  the per-project lockfiles.

## [2026-12-23] - Leftover files removed

- Twelve `prepare.mjs` scripts are removed. Nothing referenced them, they needed a package the repo
  does not install, and running one switched the Solana CLI to mainnet. The program files they
  downloaded are committed under each project's `tests/fixtures`.
- `.reference/ANCHOR-1.0-MIGRATION.md` is removed. The migration it described is finished.
- The two `package.json` files in `nft/metadata-pointer` are removed. They only wrapped
  `anchor build` and `anchor test`, and the READMEs no longer list `pnpm install`.
- The order-book READMEs show the output of the current 54 tests.

## [2026-12-23] - Quasar tests use spl-token-interface 3.0.0

- The 24 Quasar projects that use `spl-token-interface` in their tests pinned 2.0.0. They pin 3.0.0,
  the current release. No test code changed, and five lockfiles that held both versions hold one.

## [2026-12-23] - TypeScript is no longer a dependency

- The root `package.json` listed `typescript` and `@types/node`. The repo has no TypeScript files
  and nothing runs the compiler, so both are removed. The one script, a plain Node `.mjs` file,
  does not use them.

## [2026-12-23] - pnpm 12

- The repo's tooling (Biome, husky, lint-staged) installs with pnpm 12.30.1, up from 10.33.0.
  `pnpm-lock.yaml` gains the section pnpm 12 writes for the package manager itself.

## [2026-12-23] - Transfer hook examples use the same SPL crate versions

- Five transfer hook examples (account-data-as-seed, allow-list, counter, hello-world,
  transfer-switch) used `spl-transfer-hook-interface` 0.9.0, `spl-tlv-account-resolution` 0.9.0 and
  `spl-discriminator` 0.4.1 in their Anchor v2 and Anchor v1 versions, where allow-block-list and
  transfer-cost use 2.1.0, 0.11.4 and 0.5.2. All seven use the newer versions.
- The older crates pulled a second, Solana 2.x copy of many crates into each lockfile. That copy is
  gone, and comments that explained working around it are removed.
- Program behaviour is unchanged.

## [2026-12-23] - Crate versions are written the same way across projects

- Four Anchor v1 projects (cnft-burn, cnft-vault, cutils, metadata-pointer) used `solana-pubkey`
  3.0.0 in their tests where the Anchor v2 versions use 4.3. They use 4.3.
- `solana-account`, `solana-clock`, `solana-native-token`, `borsh`, `sha3`,
  `spl-tlv-account-resolution` and `spl-discriminator` were written with different precision in
  different projects while resolving to the same version. Each is written one way. The lockfiles
  for these are unchanged.

## [2026-12-23] - Anchor v1 projects and CI are on Anchor 1.2.2

- Anchor v1 projects asked for `anchor-lang` and `anchor-spl` 1.2.1 and CI installed anchor-cli
  1.2.1, while every lockfile resolved the libraries to 1.2.2. The projects ask for 1.2.2, CI
  installs anchor-cli 1.2.2, and the READMEs name 1.2.2. The lockfiles are unchanged.

## [2026-12-22] - Toolchain versions line up

- Every `Anchor.toml` named Solana 3.1.8 in `solana_version`, while CI installs the Solana CLI
  4.3.2 and the LiteSVM tests run the 4.3.2 runtime. They name 4.3.2.
- The Biome workflow ran on Node 20.20.2 and the Anchor workflows on Node 26.13.1. Both use
  26.13.1.

## [2026-12-22] - Frontend apps removed

- Removed the three TypeScript frontend apps: `finance/managed-fund/anchor/app` and
  `finance/managed-fund/anchor-v1/app` (Vite), the allow/block-list token's Next.js app in
  `tokens/token-extensions/transfer-hook/allow-block-list-token` (with the `src/` IDL exports in
  its `anchor/` and `anchor-v1/` folders), and `nft/metadata-pointer/app` (Next.js). They used
  `@solana/web3.js` v1 and sent legacy transactions, and none of them tested the programs. Every
  program and its Rust tests stay, and the tests send v1 transactions.
- Removed managed-fund's `PRODUCT.md` files, which described the frontend.
- Removed the "Managed fund app" job from the TypeScript workflow.
- The READMEs no longer describe the apps.

## [2026-12-22] - Rust 1.100.1

- `rust-toolchain.toml` moves from Rust 1.99.1 to 1.100.1, for every workflow. The repository
  was held below 1.100 because Quasar 0.1.0's IDL build could not find its dependencies under
  1.100's Cargo build-dir layout (issue #239). The examples now use Quasar 0.2.0, which builds
  on 1.100.
- The Anchor v1, Anchor v2 and Quasar examples, the root workspace and the Kani proof crates
  build, lint and pass their tests on 1.100.1.
- Cargo 1.100's new `unused_dependencies` warning reported `spl-token` and
  `spl-associated-token-account` as unused in the Anchor v2 options, perpetual futures and prop
  AMM programs. Nothing used them, so they are removed, from the Anchor v1 copies too: the root
  clippy run does not cover those, but they had the same two unused lines. These are the only
  example changes.

## [2026-12-22] - Quasar examples move to Quasar 0.2.0

- Every Quasar example now builds on Quasar 0.2.0 (`0.2.0-release`, rev `1515a67`) instead of
  0.1.0 (rev `be60fca`). 0.1.0 could not build with Solana CLI 4.x, which builds SBPFv3, or with
  Rust 1.100 (issue #239). 0.2.0 is a rewrite, so the program code, `Quasar.toml` and every test
  changed. Tests now run the built program under Mollusk through `quasar-test`.
- The Quasar workflow now installs Solana CLI 4.3.2, the same version as the Anchor workflows, and
  the root `rust-toolchain.toml` moves from Rust 1.99.0 to 1.99.1, the oldest Rust the 0.2.0 test
  dependencies build with. Rust 1.100 no longer breaks Quasar and comes in a separate change.
- Breaking for clients: 0.2.0 changes some wire formats and error codes. Each example's CHANGELOG
  lists the changes that affect it.
- `docs/quasar-0.2-migration.md` explains how to port a 0.1.0 program.

## [2026-12-22] - PDA mint authority: only the upgrade authority creates the token

- The create instruction could be called by any wallet, in all three versions. It creates the
  program's one token with the name, symbol and URI the caller passes (in the Quasar version, the
  decimals), and nothing can change them afterwards, so the first wallet to call it after
  deployment fixed them for good.
- The signer must be the program's upgrade authority, read from the program's `ProgramData`
  account. Any other wallet is refused with `NotUpgradeAuthority`. Any wallet can still mint.
- Breaking for clients: one new read-only account, `program_data`, after `payer`.

## [2026-12-22] - PDA rent payer: only the upgrade authority sets up the rent vault

- `init_rent_vault` could be called by any wallet, in all three versions. It creates the one rent
  vault config and records its caller as the only wallet that may spend from the vault, so the
  first wallet to call it after deployment held that role for good.
- The signer must be the program's upgrade authority, read from the program's `ProgramData`
  account. Any other wallet is refused with `NotUpgradeAuthority`.
- Breaking for clients: one new read-only account, `program_data`, after `rent_vault_config`.

## [2026-12-22] - Managed fund: only the upgrade authority sets up the mock swap router

- `initialize_router` in the mock swap router that ships with managed fund could be called by any
  wallet, in all three versions. It creates the one `router_config` account and records its caller
  as the authority that sets swap rates, so the first wallet to call it after deployment controlled
  the rates for good.
- The signer must be the router program's upgrade authority, read from its `ProgramData` account.
  Any other wallet is refused with `NotUpgradeAuthority`.
- Breaking for clients: one new read-only account, `program_data`, after `router_config`. The
  managed fund program is unchanged.

## [2026-12-22] - Betting market: only the upgrade authority creates the config

- `initialize_config` could be called by any wallet, in all three versions. It creates the one
  config account for the deployed program and records its caller as the admin, so the first wallet
  to call it after deployment became the admin for good, and chose the betting token, the fee and
  the fee recipient.
- The signer must be the program's upgrade authority, read from the program's `ProgramData`
  account. Any other wallet is refused with `NotUpgradeAuthority`.
- Breaking for clients: one new read-only account, `program_data`, after `config`.

## [2026-12-22] - Order book, options, perpetual futures and prop AMM: only the upgrade authority creates a market

- `initialize_market` (order book, options, prop AMM) and `initialize_pool` (perpetual futures)
  could be called by any wallet, in all three versions of each program. A market's address comes
  from its token pair (for perpetual futures, its collateral token and oracle feed), so there is
  one per pair, and the first caller fixed its fees, its other parameters and who runs it. An
  attacker could create the market for a pair first, with parameters that favour them.
- The signer of each of these instructions must be the program's upgrade authority, read from the
  program's `ProgramData` account. Any other wallet is refused with `NotUpgradeAuthority`. This is
  the check token swap's `initialize_config` already makes.
- Breaking for clients: each instruction takes one new read-only account, `program_data`.
- A program whose upgrade authority has been removed can create no new markets.
- Token swap: three garbled comments in the Anchor v2 test file are corrected.

## [2026-12-21] - Transfer cost: the Quasar hook charges the fee

- The Quasar version of the transfer cost hook only counted transfers. `transfer_hook()` now does
  what the Anchor versions do: it moves a fee in wrapped SOL, one lamport for each minor unit of
  the token transferred, from the sender's wrapped SOL token account to the delegate's, signing as
  the delegate PDA (seeds `"delegate"`). Every holder approves the delegate PDA to spend their
  wrapped SOL, and a transfer fails if the sender has not, or has approved less than the fee.
- `initialize_extra_account_meta_list()` now writes the same seven accounts as the Anchor versions,
  in the same order: the wrapped SOL mint, the Classic Token Program, the associated token
  program, the delegate, the delegate's and the sender's wrapped SOL token accounts, and the
  mint's counter. It also requires the mint to be a mint of either token program.
- `transfer_hook()` refuses a mint whose transfer hook is another program, with
  `MintDoesNotUseThisHook`. Without this, another mint's hook program could call this one during
  its own transfer and charge a wallet that never sent this token. It refuses a fee token other
  than wrapped SOL with `FeeTokenIsNotWrappedSol`, and a count at its maximum fails with
  `CounterOverflow`, the code the Anchor versions use.
- The counter is a typed `Counter` account that stores its PDA bump: a 1-byte discriminator, the
  `u64` count and the bump. It was 16 raw bytes. A counter created by the earlier program is not
  readable by this one.
- The program is split into `src/instructions/`, `src/state.rs`, `src/errors.rs`,
  `src/extra_account_metas.rs` and `src/token_extensions.rs`.
- The tests send `TransferChecked` instructions to the Token Extensions Program, which reads the
  list, finds the seven accounts and calls `transfer_hook()`.

## [2026-12-20] - Perpetual futures: liquidation charges the close fee first

- `liquidate_position` charged no close fee in any of the three versions, while `close_position`
  charges `close_fee_bps` of the position's size. A trader whose position could be liquidated
  avoided the close fee by liquidating it from a second wallet of theirs, which also collected the
  liquidator's fee. A liquidation now splits the remaining equity in this order: the close fee, the
  liquidator's fee, then the trader's refund. No account or argument changes.
- A liquidator of a position with little equity left is paid less than before, because the close
  fee is taken first.

## [2026-12-20] - Perpetual futures: funding counts in LP share prices and in the close haircut

- Liquidity provider (LP) share prices now include accrued funding in all
  three versions. The `Pool` layout adds `net_entry_funding`. Withdrawals
  remain limited to available liquidity.
- Voluntary closes combine price profit or loss with funding before the
  haircut. The pool reduces only positive net claims and collects net
  charges in full.

## [2026-12-18] - Quasar transfer hooks: the Token Extensions program can find the extra accounts

- The Quasar versions of the account data as seed and allow/block list transfer hooks wrote the
  seeds in a mint's ExtraAccountMetaList in a format the Token Extensions program does not read:
  a seed count first, then type 0 for a literal and type 1 for account data. The Token Extensions
  program could not work out the counter or the recipient's `ABWallet` from that, so every real
  transfer of such a token failed. Both now write the `spl-tlv-account-resolution` format the
  Anchor versions produce: the seeds one after another with no count, a literal as
  `[1, length, bytes]` and account data as `[4, account index, data index, length]`.
- `init_mint` and `attach_to_mint` in the allow/block list program now write the list with one
  shared function, `write_ab_wallet_extra_metas`.
- The Quasar counter and allow list hooks already wrote the right bytes and are unchanged. The
  transfer switch hook is fixed separately.
- Each Quasar transfer hook (hello world, counter, account data as seed, transfer cost, allow list,
  allow/block list) has a new test that reads the list with `spl-tlv-account-resolution`, the
  crate the Token Extensions program uses, and checks the seeds against the Anchor version's.
## [2026-12-18] - Betting market: claims are paid in the betting token only

- `claim_refund` and `claim_winnings` in the Anchor v2 and Anchor v1 betting market programs did
  not check `token_mint` against the config, so they paid from the event's token account for
  whatever token the caller passed. Both now take the `config` account and refuse any token but the
  config's. Breaking for clients: one new account, `config`, on both instructions.
- The Quasar version is unchanged: its event has one vault at a fixed address.

## [2026-12-18] - Finance programs refuse tokens with a transfer fee

- The Anchor v2 and Anchor v1 versions of fundraiser, options, betting market, order book and token
  swap accepted any Token Extensions token. With the transfer fee extension the token program
  keeps part of every transfer, so a vault receives less than the amount the program records, and
  the last users to withdraw cannot be paid in full. The instruction that registers a token
  (`initialize_fundraiser`, `initialize_market`, `initialize_config`, `initialize_pool`) now fails
  with `TransferFeeNotSupported` when the token has that extension.
- Token Extensions tokens without the extension are still accepted. The Quasar versions take
  Classic Token Program tokens only and are unchanged.

## [2026-12-18] - Managed fund: a depositor's slippage stays with the depositor

- `deposit` in the managed fund programs (Anchor v2, Anchor v1, Quasar) fixed the share count from
  the USDC sent, before it ran the swaps. A swap may deliver up to `max_slippage_bps` less than the
  oracle price says, so the depositor was minted shares for value the fund never received, and
  every holder shared the loss. `deposit` now runs the swaps first and mints shares for the value
  they added to the fund at the oracle price. `minimum_shares` is checked against that count.
- The Kani crate models the new pricing and adds
  `proof_deposit_slippage_is_not_shared_with_holders`.

## [2026-12-18] - Token swap: only the upgrade authority creates the config

- `initialize_config` in the token swap programs (Anchor v2, Anchor v1, Quasar) took any signer as
  `payer` and recorded whatever `admin`, fee and admin share that caller passed. The config is
  created once per program and every pool uses it, so the first wallet to call after a deploy could
  name itself admin with a fee of up to 99.99% and an admin share of up to 99.99%, for good.
  `payer` must now be the program's upgrade authority, read from the program's `ProgramData`
  account. Any other caller gets `NotUpgradeAuthority`.
- Breaking for clients: `initialize_config` takes a new `program_data` account.

## [2026-12-18] - PDA mint authority: the READMEs say anyone can mint

- The PDA mint authority READMEs said the program "controls issuance". The mint instruction has no
  check on the caller, so any wallet can mint any amount. The overview README has a new section,
  "Who can mint", which says so and lists the rules a real program would add. No program code
  changed.

## [2026-12-18] - Transfer cost hook: transfers no longer stop after 255

- **A token using the transfer cost hook could be transferred 255 times, then never again.** The
  hook's counter was one byte, and the hook fails when adding one would overflow it. The 256th
  transfer of a token, and every transfer after it, failed. The count is now a `u64` in all three
  versions. Each version has a test that runs the hook with the count at 255.

## [2026-12-18] - Quasar counting hooks refuse calls outside a transfer

- **Anyone could add to a hook's count without moving a token.** The Quasar versions of the
  counter, transfer cost and account-data-as-seed transfer hooks ran for any caller. A wallet
  could send the hook instruction directly and be counted as a transfer. The hooks now check that
  the source token account is owned by the Token Extensions program, belongs to the mint and owner
  passed in, and has its `transferring` flag set, as the Anchor versions already do. A direct call
  fails with `TransferError::IsNotCurrentlyTransferring`. Each has a test that calls the hook
  outside a transfer.

## [2026-12-18] - CPI Guard: one recipient token account per token

- **`cpi_transfer` worked for the first token only.** Both Anchor versions of the CPI Guard example
  sent tokens to one token account for the whole program, at the seed `"pda"`. A token account
  holds one token, so the first token transferred fixed the account to its mint and `cpi_transfer`
  failed for every other token. The recipient token account is now at the seeds `"pda"` and the
  mint address. Each Anchor version has a test that transfers two tokens. The Quasar version
  takes the recipient token account from the caller and is unchanged.

## [2026-12-18] - Transfer SOL: the account being debited must sign

- **`transfer_sol_with_program` took SOL from any account the program owns, with no signature.**
  The instruction moves lamports directly, which a program can do for any account it owns. It
  checked the owner and nothing else, so anyone could name someone's program-owned account as the
  payer and their own wallet as the recipient. The payer must now sign, in all three versions.
  Each version has a test where another wallet tries to move the SOL.

## [2026-12-18] - Allow block list (Quasar): `remove_wallet` only closes wallet entries

- **`remove_wallet` closed any account the program owns.** The Quasar version's accounts carry no
  type tag, and `remove_wallet` did not check which account it was given. The list authority could
  pass the config or a mint's ExtraAccountMetaList and have it closed, with its SOL sent to the
  authority. The handler now checks the account is owned by the program, is the size of a wallet
  entry, and is at the address derived from the wallet it stores. The Anchor versions already
  check the account type. Two new tests cover a refused account and a real wallet entry.

## [2026-12-18] - Transfer hook counters: one counter per token

- **Only the first token set up could ever use the counter and transfer cost hooks.** Both example
  programs kept one counter for the whole program, at the seed `"counter"`, and created it while
  setting up a token's hook accounts. Setting up a second token failed because the counter already
  existed, so whoever set up a token first, on a shared deployment, shut every other token out. The
  counter is now at the seeds `"counter"` and the mint address, in all three versions of both
  programs, so each token has its own. Each version has a test that sets up two tokens.
- The Quasar versions now write the counter's seeds into the ExtraAccountMetaList in the layout
  the Token Extensions program reads. The old bytes did not decode to the counter's address.

## [2026-12-18] - cNFT vault: only the upgrade authority creates the vault

- **The first wallet to call `initialize_vault` became the vault's authority.** In all three
  versions of the cNFT vault example, anyone could call `initialize_vault` before the deployer did.
  The vault can only be created once and its authority can withdraw every cNFT the vault holds.
  `initialize_vault` must now be signed by the program's upgrade authority. It takes the program's
  `ProgramData` account and reads the authority from it. Each version has a test where another
  wallet calls first and is refused.

## [2026-12-18] - Allow block list: only the upgrade authority creates the config

- **The first wallet to call `init_config` became the list authority.** In all three versions of
  the allow block list example, anyone could call `init_config` before the deployer did and decide
  which wallets are allowed or blocked for every token that uses the program. `init_config` must
  now be signed by the program's upgrade authority. It takes the program's `ProgramData` account
  and reads the authority from it. Each version has a test where another wallet calls first and is
  refused; the Quasar version had no test that sent an instruction before this one. The example
  app passes the new account.

## [2026-12-18] - Lean proofs for the lending market

- `finance/lending/anchor/lean-proofs/` is a Lean 4 model of the lending market's handlers, written from
  the Anchor v2 program with its exact `u128` rounding (`mul_div_floor`, `mul_div_ceil`, the kinked
  rate curve and `accrue_interest`), and theorems about it. Over any sequence of calls, across any
  number of reserves, obligations and wallets, and whatever the price feeds and health checks say:
  no liquidity token is created or destroyed, each reserve's share tokens add up to its
  `share_mint_supply`, the vault holds at least `available_liquidity`, program fees never exceed
  the pool, the accumulation factor never falls, and an obligation's collateral shares sit in its
  collateral vault. Per handler, with the real price math: depositing then redeeming never returns
  more than was deposited, a borrow or withdrawal leaves the obligation within its limit,
  liquidation only succeeds on an unhealthy obligation and seizes at most the repayment plus the
  bonus, and the borrow rate stays between the configured minimum and maximum. The project uses
  core Lean only, and `#guard` checks replay the Anchor tests' numbers on the model.
- The `lean.yml` workflow builds it alongside the other Lean projects and checks its axioms.

## [2026-12-18] - Transfer switch: only the upgrade authority names the first admin

- **The first wallet to call `configure_admin` became the admin.** In all three versions of the
  transfer switch example, anyone could call `configure_admin` before the deployer did and take
  control of every wallet's switch. The first call must now be signed by the program's upgrade
  authority. `configure_admin` takes the program's `ProgramData` account and reads the authority
  from it. Changing the admin later still needs the current admin's signature. Each version has a
  test where another wallet calls first and is refused.

## [2026-12-17] - PDA rent payer: only the vault's authority spends from the vault

- **Any wallet could empty the rent vault.** In all three versions of the PDA rent payer example,
  `create_new_account` let any signer have the shared vault pay the rent for a new account. The new
  account is an ordinary System Program account that the caller's keypair controls, so the caller
  could move the lamports out and repeat. `init_rent_vault` now records the calling wallet as the
  vault's authority in a new `RentVaultConfig` account and can be called once, and
  `create_new_account` requires that wallet's signature. Each version has a test that runs the
  attack.

## [2026-12-17] - Pyth example reads only fully verified price updates

- **The programs read price updates that the guardian set had not vouched for.** Anyone can post a
  price update to the Pyth Receiver with fewer guardian signatures than a quorum. The receiver
  stores it with the verification level `Partial`. All three versions of the Pyth example read such
  an update like any other. `read_price` now requires the level `Full`.
- The Quasar version read the account at fixed byte offsets without checking it was a
  `PriceUpdateV2`, and a `Partial` update has its fields one byte later, so it read the price and
  publish time from the wrong bytes. It now checks the discriminator first.
- Each version has a test with a partially verified update, and the Quasar version has one with a
  Pyth Receiver account that is not a price update.

## [2026-12-17] - Transfer switch checks the switch of the wallet that owns the tokens

- **A wallet whose switch was off could still move its tokens through a delegate.** In all three
  versions of the transfer switch example, the hook checked the switch of the transfer authority.
  A wallet with its switch off could approve a delegate whose switch was on, and the delegate's
  transfer passed. The extra account list now derives the switch from the `owner` field of the
  source token account, the hook checks the switch belongs to that owner, and each version has a
  test that runs the attack. Extra account lists created by an older build name the old switch and
  need to be created again.
- The Quasar version wrote its extra account list with the wrong seed encoding, so Token Extensions
  could not resolve a wallet's switch from it. It now writes the account data seed in the
  `spl-tlv-account-resolution` format.

## [2026-12-17] - PDA mint authority: the token can be created at an address that already holds SOL

- **Anyone could stop the token from ever being created by sending SOL to the mint address
  first.** In the Anchor and Quasar PDA mint authority example, the mint is at a program derived
  address that anyone can work out, and the program created it with the System Program's
  `CreateAccount`, which refuses an address that already holds lamports. The Anchor program now
  falls back to a top-up, `Allocate` and `Assign` when the address holds lamports, and the Quasar
  program uses `init_account`, which does the same. Each has a test that funds the address first.
  The Anchor v1 version uses Anchor's `init`, which already handles this.

## [2026-12-17] - Metadata pointer game data accounts get their own address prefix

- **A player could block NFT minting for everyone by starting a level named `nft_authority`.** In
  the Anchor and Anchor v1 metadata pointer example, a level's `GameData` account was at the
  program derived address with the level name as its only seed, and the caller picks the level
  name. The level name `nft_authority` gave the address of the program's `nft_authority` account.
  Before the first mint, `init_player` or `chop_tree` with that level name created a `GameData`
  account there, and `mint_nft` and `chop_tree` then failed for every player. The `GameData` seeds
  are now `["game_data", level_seed]`, and
  `test_init_player_refuses_a_level_name_that_lands_on_the_nft_authority_account` runs the attack.
  The example app derives the new address.

## [2026-12-17] - Metadata pointer game writes only to the player's own NFT

- **Any player could rewrite the `wood` field of any NFT the program had minted.** In the Anchor
  and Anchor v1 metadata pointer example, `chop_tree` wrote the caller's wood count into whatever
  mint the caller passed. The program's `nft_authority` account is the metadata update authority of
  every NFT it mints, so it signed the write for an NFT held by someone else. `chop_tree` now takes
  the player's token account and requires it to hold the NFT, and
  `test_chop_tree_refuses_an_nft_the_player_does_not_hold` runs the attack. The example app passes
  the new account.

## [2026-12-17] - NFT operations: only a collection's creator verifies NFTs into it

- **Anyone could verify their own NFT as a member of someone else's collection.** In all three
  versions of the NFT operations example, `verify_collection` accepted any signer. The program's
  shared `authority` account is the Metaplex update authority of every collection made through
  it, so it signed the verification whoever asked. `create_collection` now records the creating
  wallet in a `collection` account, `verify_collection` requires that wallet's signature, and each
  version has a test that runs the attack.

## [2026-12-16] - Lean proofs move under the Anchor v2 programs they model

- The Lean 4 projects for the escrow, the fundraiser and the token swap moved from
  `finance/<program>/lean-proofs/` to `finance/<program>/anchor/lean-proofs/`. Each is a model of
  the Anchor v2 program only, not of the Anchor v1 or Quasar versions, and the old location beside
  `anchor/`, `anchor-v1/` and `quasar/` made it look as if it covered all three. The `lean.yml`
  workflow, the proofs' own READMEs and every README that links to them follow the new paths.
  Closes #244.

## [2026-12-16] - Quasar transfer hooks check the counter account

- **Anyone could break transfers of a mint that uses a Quasar counting hook.** The Quasar
  `counter`, `account-data-as-seed` and `transfer-cost` transfer hooks added one to whatever
  account the caller passed as `counter_account`. Called directly with a mint's
  ExtraAccountMetaList in that position, the hook raised the list's length field past the end of
  the account, after which the Token Extensions program could not read the list and every transfer
  of that mint failed. Each hook now requires the counter account at its derived address, owned by
  the program, and `hook_refuses_a_counter_account_that_is_not_the_counter` runs the attack in
  each.

## [2026-12-16] - Resizing accounts example checks who updates a message

- **Anyone could overwrite another wallet's message and take its rent.** In all three versions of
  the resizing accounts example, `update` accepted any signer for any message account. Replacing a
  long message with an empty one shrank the account and paid the freed rent to the caller. The
  message account now stores the wallet that created it as `authority`, `update` requires that
  wallet's signature, and each version has a test that runs the attack.

## [2026-12-16] - Transfer cost hook charges only for its own mints

- **Another token's hook program could charge any holder's wrapped SOL.** The Anchor and Anchor v1
  transfer cost hooks collect their fee through an approval each holder gives the hook's
  `delegate` account, and refused calls made outside a transfer by reading the source account's
  `transferring` flag. That flag is also set while a different mint's hook program is being called.
  An attacker could create a token with their own hook program, send it to an account they opened
  in the victim's name, and have that program call this hook with the victim's accounts and an
  amount of the attacker's choosing, moving the victim's approved wrapped SOL into the hook's fee
  account. The hook now also requires the mint to name this program as its transfer hook, and
  `test_hook_refuses_a_mint_that_uses_another_hook_program` runs the attack.
- **The transfer counter is writable.** `counter_account` was not marked `mut`, so the Anchor hook
  failed on every transfer and the Anchor v1 hook never saved the count.

## [2026-12-16] - Quasar transfer switch checks the admin config account

- **Any wallet could act as the transfer switch admin.** The Quasar transfer switch's `switch`
  read the admin's public key from whatever account the caller passed as `admin_config`. A wallet
  whose switch was on could pass its own switch account, which has the same layout, and turn any
  wallet's transfers on or off. `switch` now requires the program's `admin-config` account, and
  `switch_refuses_an_admin_config_that_is_not_the_admin_config_account` runs the attack. The Anchor
  versions already bound the account to its seeds.

## [2026-12-16] - Lending obligations keep collateral and debt in different reserves

- **A position could be opened that nobody could liquidate.** The Anchor lending program let an
  obligation borrow from the reserve it had posted as collateral. `liquidate_obligation` takes the
  repay reserve and the collateral reserve as two accounts, and Anchor v2 refuses one account in
  both places, so every liquidation of that position failed with `AccountBorrowFailed`.
  `borrow_obligation_liquidity` and `deposit_obligation_collateral` now fail with
  `ReserveIsBothCollateralAndBorrow` when they would put one reserve on both sides of an obligation,
  in the Anchor and Anchor v1 versions; the Quasar version already refused.
  `obligation_cannot_borrow_from_its_collateral_reserve` runs the attack, and the lending Kani crate
  gains `proof_reserve_is_never_both_collateral_and_borrow`.

## [2026-12-16] - Managed fund deposits cannot inflate the share price

- **`finance/managed-fund` accepted a deposit that minted zero shares**, in the Anchor v2,
  Anchor v1 and Quasar copies. The fund prices shares from recorded holdings, which keeps a transfer
  straight into a vault out of the share price, but a deposit worth less than one share went
  through `deposit`, was recorded, and minted nothing. An attacker holding a supply of one share
  could double that share's price with each such deposit at no cost, since they owned every share,
  until the next depositor's USDC was itself worth less than a share and minted zero: a 1,000 USDC
  deposit with no `minimum_shares` floor went to the attacker whole. `deposit` now refuses a
  deposit that mints no shares (`ZeroSharesMinted`), and a fund's first deposit locks
  `MINIMUM_SHARES` (1,000), counted in the supply and minted to nobody, so the supply cannot be
  brought down to a few shares (`FirstDepositTooSmall` for a first deposit below that). A first
  depositor now receives `deposit - 1,000` shares. `test_share_price_cannot_be_inflated_through_deposits`
  runs the attack in each copy, and the Kani crate gains
  `proof_deposit_overpays_by_less_than_one_share` and
  `proof_inflating_share_price_costs_more_than_it_takes`.

## [2026-12-16] - Perpetual futures liquidation cannot be blocked by the trader

- **A trader could make their own position impossible to liquidate.** In the Anchor and Anchor v1
  perpetual futures, `liquidate_position` required the refund account, `trader_collateral`, to be
  the position owner's associated token account. The trader controls that account: after one
  `SetAuthority` handing it to another wallet, no account could pass the check, every liquidation
  failed, and the liquidity providers carried the position's loss. `trader_collateral` is now any
  token account of the collateral mint owned by the position's owner, and
  `test_liquidation_cannot_be_blocked_by_reassigning_the_refund_account` runs the attack.

## [2026-12-16] - Quasar perpetual futures liquidation refunds only the trader

- **A liquidator could take the trader's refund.** The Quasar perpetual futures'
  `liquidate_position` accepted any token account as `trader_collateral`, the account a liquidated
  position's remaining equity is paid into, so a liquidator could name an account of their own and
  collect that equity on top of the liquidation fee. It now requires a token account for the collateral token,
  owned by the position's owner, and `liquidation_refund_must_go_to_the_position_owner` runs the
  attack. The Anchor versions already bound the account to the owner.

## [2026-12-10] - Fundraiser claims check the mint

- **`check_contributions` accepted any mint.** In the Anchor and Anchor v1 fundraisers it took
  `mint_to_raise` without checking it against the fundraiser's mint, unlike every other handler.
  Once the target was met, the maker could pass another mint and the fundraiser PDA's account for
  it, which anyone can create, as `vault`: the fundraiser was marked claimed while the real vault
  kept every contribution, until `close_fundraiser` paid it out. `mint_to_raise` now has
  `address = fundraiser.mint_to_raise`, and `test_check_contributions_with_another_mint_fails` runs
  the attack. The Quasar fundraiser already checked it with `has_one(mint_to_raise)`. Found by the
  fundraiser's Lean model (#236); closes #240.

## [2026-12-10] - Lean proofs for the token swap

- `finance/token-swap/lean-proofs/` is a Lean 4 model of the token swap's handlers, written from
  `finance/token-swap/anchor/`, with theorems about it that hold for every `u64` amount: every pool
  a sequence of `initialize_pool`, `deposit_liquidity`, `withdraw_liquidity`, `swap_tokens` and
  `claim_admin_fees` calls can reach stays valid; on such a pool `swap_tokens` never fails with
  `MathOverflow`, `EmptyPoolReserve` or `InvariantViolated`; a swap never decreases `k`;
  depositing then withdrawing never profits; the fee split and `integer_sqrt` are exact. The
  project uses core Lean only, and `#guard` checks replay the Anchor tests' numbers on the model.
- The `lean.yml` workflow builds it alongside the escrow's and the fundraiser's, which checks
  every proof, and fails if any declaration rests on `sorry` or an axiom beyond Lean's standard
  three.

## [2026-12-10] - Lean proofs for the fundraiser

- `finance/fundraiser/lean-proofs/` is a Lean 4 model of the fundraiser's handlers, written from
  `finance/fundraiser/anchor/`, with theorems about any sequence of `initialize_fundraiser`,
  `contribute`, `check_contributions`, `refund`, `close_fundraiser` and `close_contribution`
  calls, token transfers and clock advances, across any number of fundraisers: no run creates or
  destroys a token; while a fundraiser is unclaimed its `current_amount` equals the sum of its
  open contributions and its vault holds at least that; a failed raise refunds each contributor
  exactly what they put in, with no signature needed; only the maker claims, and only once the
  target is met; and no contribution account outlives its fundraiser. `#guard` checks replay the
  Anchor tests' outcomes on the model.
- The `lean.yml` workflow builds it and checks its axioms alongside the escrow's.

## [2026-12-10] - Lean proofs for the escrow

- `finance/escrow/lean-proofs/` is a Lean 4 model of the escrow's handlers, written from
  `finance/escrow/anchor/`, with theorems about any sequence of `make_offer`, `take_offer` and
  `cancel_offer` calls and token transfers, across any number of offers: no run creates or
  destroys a token; every open offer's vault holds at least what its maker deposited; only a take
  or the maker's cancel closes an offer; a successful take pays the taker at least
  `minimum_token_a_out` for at most `maximum_token_b_in`, even after the maker cancels and
  re-makes the offer; and the maker's cancel always succeeds while their token-A ATA exists.
  `#guard` checks replay the Anchor tests' outcomes on the model.
- A `lean.yml` workflow builds it and checks its axioms on every push and pull request. It installs
  elan from the v4.5.0 release archive, checked against its sha256 digest, rather than running
  elan's install script, which downloads whatever elan release is latest.

## [2026-12-10] - Every merge to main is built

- **Quasar is held on Solana CLI 3.1.14; every other workflow uses 4.3.2.** From Agave 4.x,
  `cargo build-sbf` targets SBPFv3 by default, and the pinned quasar-cli (`be60fca`) always runs it
  with platform tools v1.52, which cannot build SBPFv3. On 4.3.2 every Quasar project fails, and
  `quasar build` has no option to pass `--arch v0` through. A banner comment on the install step
  in `quasar.yml`, a note beside the 4.3.2 install in both Anchor workflows, and a warning on every
  Quasar run say so. The pin lifts when a quasar-cli release builds with a 4.x CLI.
- No workflow uses `heyAyushh/setup-solana` any more, which has had no release since December
  2024. The Quasar workflow downloads Solana CLI 3.1.14 from Agave's GitHub release, as the Anchor
  workflows already did for 4.3.2.
- The Anchor v1, Anchor v2 and Quasar workflows no longer cancel a run on `main` when the next
  merge lands. A push to `main` builds only the projects it changed, so the cancelled run's
  projects were never built: merging #214 23 seconds after #213 left #213's escrow changes
  unbuilt on `main`. Each commit on `main` now runs in its own concurrency group; a pull
  request's newer push still cancels its older run.

## [2026-12-09] - Vaults that anyone could create first no longer block a program

- Several Anchor programs created a token account with `init` at an address anyone can work out
  in advance: an associated token account owned by a PDA whose seeds are public. Anyone could
  create that account first, and `init` then failed, for good, because the program never closes
  it or closes it only from a state that can no longer be reached. Each now uses
  `init_if_needed`, in both Anchor copies, with a regression test that creates the account first:
  - escrow `make_offer` (the vault), for that maker and `id`;
  - fundraiser `initialize_fundraiser` (the vault), for that maker and mint;
  - token-swap `initialize_pool` (both reserves), for that pair of mints;
  - betting-market `initialize_event` (the vault), for that event id;
  - managed-fund `initialize_fund` (the USDC vault) and `add_asset` (each asset's vault), for
    that fund index and asset;
  - token-extensions basics `transfer_token` (the receiver's token account), which failed for
    every receiver who already had one, including on a second transfer.
- The Quasar copies are not affected. Escrow and fundraiser create their vaults with
  `init(idempotent)`; token-swap, betting-market and managed-fund keep their vaults at PDAs,
  which only the program can create; token-extensions basics transfers to an existing account
  and creates none.

## [2026-12-08] - CI pins every toolchain

CI builds are now repeatable: nothing a workflow uses changes unless a commit here changes it.

- `rust-toolchain.toml` at the repository root names Rust 1.99.0 with clippy and rustfmt. Every
  workflow job that compiles Rust installs it with `rustup toolchain install`, in place of
  `dtolnay/rust-toolchain@stable` or the runner image's own Rust, which GitHub moves to each new
  stable release. The Quasar build job's separate 1.99.0 pin is gone; the file explains why 1.99.
- Every job runs on `ubuntu-26.04` rather than `ubuntu-latest`.
- Every action is pinned to a commit SHA, with its tag in a comment. Dependabot's existing
  `github-actions` updates propose new SHAs as pull requests.
- Node is exact: 26.13.1 in the Anchor workflows (it was `lts/*`) and 20.20.2 in the TypeScript
  workflow (it was `20`).
- sccache is 0.21.0 and Kani is 0.68.0; both actions installed their latest release before.
- A build no longer fails when GitHub's cache service refuses sccache (HTTP 503, egress over the
  account limit). The Anchor and Quasar jobs start the sccache server once, keep it running for
  the job, and build without sccache if it cannot start.
- The prop-amm Kani proofs fit inside the job's 45-minute limit again; the weekly run had timed out
  on the sell-side harness every week. The buy and sell harnesses loop over each decimal exponent
  instead of leaving them symbolic, which checks the same cases. The buy side's amount and price
  bounds go from 8 bits to 7, because its divisor (the ask) is still symbolic. All four harnesses
  finish in under 30 minutes.
- A change to `rust-toolchain.toml` builds every Anchor v1, Anchor v2 and Quasar project, on a
  pull request and on the push to `main`, as a change to the workflow file already did on a pull
  request. A push to `main` that changes the workflow file now builds everything too; before, it
  only built projects whose own files changed, so it built nothing.

## [2026-12-08] - README banner and book graphic

- A new banner in the Quicknode book's type: the Quicknode mark, the title in Inter Display
  Light, and a byline naming the three frameworks. It is
  `assets/quicknode-solana-program-examples-banner.png`; `assets/banner.png` is gone.
- The book section shows the hardcover, at full width, in place of the small flat cover. The
  image is `assets/building-financial-software-on-solana.jpg`; `assets/book-cover.png` is gone.
- The book section links the hardcover on Amazon as well as the paperback.

## [2026-12-08] - Quasar CI on Rust 1.99

- The Quasar build job pins Rust 1.99.0. Rust 1.100 always uses Cargo's new build-dir layout,
  which has no flat `target/<profile>/deps/`. The pinned `quasar-cli` links its IDL runner
  against that directory, so every `quasar build` failed with "can't find crate for
  `quasar_lang`".
- The order book's `place_order` iterates `plan.fills` directly instead of by index, which
  Rust 1.100's clippy rejects as `needless_range_loop`.

## [2026-12-08] - Committed lockfiles, LiteSVM pinned to 0.18.2

Every Cargo workspace now commits its `Cargo.lock` (180 of them: one per Anchor v2, Anchor v1 and
Quasar project, plus the Kani proof crates and the Quasar helper crates). Until now `.gitignore`
excluded them, so each CI run resolved dependencies fresh, and the weekly Anchor v2 build on
2026-12-07 failed with nobody touching the code: LiteSVM 0.18.3, published 2026-12-01, turns on
`account_data_direct_mapping`, and the cross-program-invocation tests began failing with
`ExternalAccountDataModified`.

- Every `litesvm` dependency is `=0.18.2`, and every lockfile resolves 0.18.2, including the
  projects that only reach LiteSVM through `anchor-v2-testing` or `solana-kite`. The repository
  moves to 0.18.3 in one change later.
- The Quasar workflow no longer runs `cargo generate-lockfile` before `quasar build`; a project
  without a committed lockfile fails with an error that says so.
- The ten transfer-hook Anchor lockfiles resolve `five8` 1.0 and `five8_const` 1.0 against
  `five8_core` 1.0. Generated with LiteSVM held at 0.18.2, they had picked `five8_core` 0.1.2,
  which `five8`'s `>=0.1.1, <2` range allows but which implements `std::error::Error` for
  `DecodeError` only behind its `std` feature, so `solana-keypair` 3.1.2 failed to compile.

## [2026-11-30] - Anchor v1, Anchor v2 and Quasar only

The repository now ships only the frameworks it recommends writing Solana programs in: Anchor v1,
Anchor v2 and Quasar, which generate account checks from declared constraints. The Pinocchio
(14), native Rust (26) and sBPF assembly (4) implementations are removed, with their CI workflows
(`pinocchio.yml`, `native.yml`, `solana-asm.yml`), their root workspace members and the
workspace dependencies only they used. A new README FAQ entry, *Which framework should I use to
write a Solana program?*, gives the reasons, and `CONTRIBUTING.md` no longer accepts versions in
those frameworks.

- **Token Extensions - Multiple Extensions** existed only as a native program. It is now in
  Anchor v1, Anchor v2 and Quasar: one mint with MintCloseAuthority and NonTransferable, with
  tests that check both extensions and that a transfer fails.
- The **Unity game** under `nft/metadata-pointer/unity/` is removed: 7.9 MB of C# (.NET), shaders
  and scenes, including vendored copies of DOTween and Frictionless, with no tests or CI. The
  `nx.json` and `package.json` the scaffolding left in `nft/metadata-pointer/` go with it; the
  example's Next.js app in `app/` never used them.
- **Shank and Codama** is removed: it generated an IDL for a native program, and Anchor and
  Quasar generate their own.
- The escrow's Kani lamport-close harness modelled the native program's `close_offer_account`.
  It now documents the same compute-then-commit order in Anchor's `close = maker` constraint,
  which is what the remaining escrow versions use.

## [2026-11-14] - Anchor v2 examples on Anchor 2.0.0-rc.4

Anchor 2.0.0-rc.3 replaced v2's duplicate mutable account check with the borrows each
account wrapper takes on account data, removed the `unsafe(dup)` constraint, and made
`Context::remaining_accounts()` infallible. 2.0.0-rc.4's changelog lists only TypeScript
client changes, but it also ships anchor#5185, which takes heap-allocated types out of
v2's public API: `Box` accounts are gone, CPI account lists and `declare_program!`
instruction data go in fixed-capacity buffers the caller sizes, and onchain CPIs take a
`CpiInstruction` rather than a `solana_instruction::Instruction`. anchor#4891 also drops
`Interface`'s lifetime parameter.

### Changed

- All 56 Anchor v2 examples move `anchor-lang` and `anchor-spl` from `2.0.0-rc.2` to
  `2.0.0-rc.4`, and `anchor-v2-testing` from revision `a2066021` to `2cdb58ba`, the
  commit the `v2.0.0-rc.4` tag points at. `wincode` stays on 0.6, which rc.4 also uses.
- The Anchor v2 workflow installs and caches `anchor-cli 2.0.0-rc.4`. Every Anchor v2
  README, `CONTRIBUTING.md`, the root `README.md` and `docs/anchor-v2-migration.md` name
  rc.4.
- `token-minter`'s and `transfer-tokens`' `mint`, and `transfer-switch`'s
  `configure_admin`, mark the fields that may name the same account `#[account(mut)]`
  instead of `#[account(unsafe(dup))]`. `Signer`, `SystemAccount` and `UncheckedAccount`
  take no borrow on account data, so they may alias with no constraint.
- The eleven calls to `remaining_accounts()` in `cnft-burn`, `cnft-vault`, `cutils`,
  `lending`, `managed-fund`, `order-book` and `transfer-fee` drop the `?`. The method
  returns `&[AccountView]`; `transfer-fee`'s `harvest` copies it with `.to_vec()` to
  build `CpiHandleMut`s, which take `&mut AccountView`.
- The 245 `Box<...>` account fields across nine finance examples, `transfer-cost` and
  `allow-block-list-token` are unboxed, and the comments and `order-book` README notes
  that explained the boxing are removed. No Anchor v2 example exceeds the 4 KB stack
  frame unboxed. The three `**context.accounts.x = ...` assignments become `*...`.
- The 81 `Interface<'static, TokenInterface>` fields are `Interface<TokenInterface>`.
- All 176 `CpiContext::new` and `CpiContext::new_with_signer` calls name their account
  capacity, `CpiContext::<_, N>`, with `N` the number of accounts in the CPI's accounts
  struct.
- `transfer-fee`'s `harvest` takes at most `MAX_HARVEST_SOURCES` (16) token accounts and
  sizes its `CpiContext` for the mint plus that many; more fail with the new
  `TooManyHarvestSources` error, which `test_transfer_fee_full_flow` checks.
- `cross-program-invocation`'s `hand` passes `switch_power` the `FixedVec` instruction-data
  buffer the generated CPI function takes onchain, and refuses a `name` over
  `MAX_NAME_LEN` (32) bytes with the new `NameTooLong` error.
  `test_pull_lever_name_length_limit` tests a 32-byte and a 33-byte name.
- `cnft-burn`, `cnft-vault` and `cutils` build their Bubblegum and account-compression
  CPIs as a local `OwnedInstruction`, which implements `CpiInstruction`.
- `order-book`'s `place_order` calls `BorshAccount::load_mut` without `unsafe`; the
  method is safe in rc.4.
- `escrow`'s `test_make_offer_rejects_same_mint` and `options`'
  `test_writer_cannot_buy_their_own_option` expect `AccountBorrowFailed`, the error a
  mutable account in two slots now fails with.
- `docs/anchor-v2-migration.md` replaces "Duplicate Mutable Accounts Are Rejected" with
  "Duplicate Accounts Fail Through Borrows", and covers unboxed accounts, `CpiContext`
  capacities, `declare_program!` data buffers, `OwnedInstruction` and the safe
  `load_mut`.
- `basics/transaction-v1/anchor/README.md` states that `@anchor-lang/core` 2.0.0-rc.4
  needs `@solana/kit` 8.5 or later and builds v1 transaction messages by default.

## [2026-11-07] - Transfer Hook - Whitelist becomes Transfer Hook - Allow List, with no size limit

The whitelist example kept every allowed address in one account, capped at eleven,
shared by every mint. Its setup instruction used `init_if_needed` and made whoever
called it the list's authority, so anyone could take over the list by setting up a
hook for a mint of their own. The example now lives at
`tokens/token-extensions/transfer-hook/allow-list/`, and is rebuilt around one
account per allowed wallet.

### Changed

- `whitelist/` is renamed `allow-list/`, in all three variants (Anchor v1, Anchor v2,
  Quasar). The Anchor crate is `transfer-hook-allow-list` and the Quasar crate
  `quasar-transfer-hook-allow-list`; the program ID is unchanged.
- Each mint has its own **allow list** account, at a PDA with seeds `"allow_list"` and
  the mint, holding the list's `authority`. Each allowed wallet has an **allowed
  wallet** account, at a PDA with seeds `"allowed_wallet"`, the mint and the wallet,
  so the list has no size limit.
- `add_to_whitelist` is replaced by `allow_wallet`, and the new `disallow_wallet`
  closes a wallet's account and returns its rent to the authority.
- `initialize_extra_account_meta_list` now requires the mint authority's signature,
  and creates the allow list with `init`, so only the issuer can set up a mint's list.
- The hook checks the wallet that owns the destination token account, not the token
  account's own address. Its one extra account is derived per transfer from the mint
  and the destination token account's owner, and a transfer to a wallet without an
  allowed wallet account fails with `RecipientNotAllowed` (Quasar: custom error 6000)
  rather than a panic.
- Tests cover allowing, disallowing, a wallet allowed for one mint only, fifty
  allowed wallets, and the attempts to create a mint's allow list without its mint
  authority, or to allow a wallet without the list's authority.
- The lending and managed-fund docs say "allow list" for "whitelist".

### Removed

- `tokens/token-extensions/transfer-hook/block-list/`, a Pinocchio-only example with no
  entry in the catalog. Allow/Block List covers the same one-account-per-blocked-wallet
  design in its Block mode, in Anchor v1, Anchor v2 and Quasar.
- `whitelist/` and `block-list/` each keep a `README.md` pointing to where the example
  went.

## [2026-11-06] - NFT examples get their own folder; realloc becomes resizing-accounts

### Changed

- The NFT examples move out of `tokens/` into a top-level `nft/` folder, matching the
  README's new NFTs section: `tokens/nft-minter` is now `nft/minter`,
  `tokens/nft-operations` is now `nft/operations`, and
  `tokens/token-extensions/nft-meta-data-pointer/anchor-example` is now
  `nft/metadata-pointer`. The two Quasar NFT examples point their `quasar-metadata`
  path dependency at `../../../tokens/quasar-metadata`, which stays where it is.
- `basics/realloc` is now `basics/resizing-accounts`, under the README title
  "Resizing Accounts". The crate names keep `realloc`, the operation the code performs.
- Each old folder keeps only a `README.md` pointing to the new location.
- The Anchor v1 READMEs of the moved examples name their own `anchor-v1/` directory
  rather than the `anchor/` one they were copied from.

## [2026-10-28] - Anchor v2 examples on Anchor 2.0.0-rc.2, sending v1 transactions

Anchor 2.0.0-rc.2's test harness, `anchor-v2-testing`, runs on LiteSVM 0.18, which
executes v1 transactions, and `solana-kite` 0.7.0 is built on the same LiteSVM line.
Together they let the Anchor v2 tests send v1 transactions, as the Anchor v1 tests
have since 2026-10-08. rc.2 needs `solana-instruction` 3.5, which LiteSVM 0.13.1's
exact `=3.2.0` pin rules out, so every crate in the root workspace moves to
LiteSVM 0.18 together.

### Changed

- All Anchor v2 examples move `anchor-lang` and `anchor-spl` from `2.0.0-rc.1` to
  `2.0.0-rc.2`, `wincode` from 0.5 to 0.6, and `anchor-v2-testing` from revision
  `3e38a121` to `a2066021`, the commit the `v2.0.0-rc.2` tag points at.
- The Anchor v2 tests move from `solana-kite` 0.4.0 to 0.7.0, so they send v1
  transactions. Kite's senders and helpers take a new last argument,
  `compute_unit_limit: Option<u32>`, and every call passes `None`: kite simulates
  the transaction and sends it with the compute units the simulation used.
- `anchor-v2-testing` no longer re-exports `LiteSVM` at its root, so the tests
  import `anchor_v2_testing::litesvm::LiteSVM`.
- The three Anchor v2 tests that build a transaction themselves (`hello-solana`,
  `options` and `order-book`, to read logs or measure compute units) build it with
  kite's `build_transaction_from_instructions` and `get_transaction_config`, with
  `MAX_COMPUTE_UNIT_LIMIT` from `solana-compute-budget`, as their Anchor v1 copies do.
- The native, Pinocchio and ASM tests in the root workspace, and the standalone
  `cross-program-invocation/native` and `escrow/native` workspaces, move from
  LiteSVM 0.13.1 to 0.18.1, with `solana-transaction`, `solana-message`,
  `solana-account` and `solana-pubkey` on the 4.x lines LiteSVM 0.18 uses. Their
  tests still send legacy transactions.
- The Anchor v2 workflow installs and caches `anchor-cli 2.0.0-rc.2`. Every Anchor
  v2 README, `CONTRIBUTING.md` and `docs/anchor-v2-migration.md` name rc.2.
- Fixes for what LiteSVM 0.18 and rc.2 changed under the examples:
  - `basics/transfer-sol/asm` finds its instruction data from the system program
    account's data length instead of a fixed offset. Agave 4.3 renamed that builtin
    from `system_program` to `solana_system_program`, and the longer name moved the
    instruction data 8 bytes. `checking-accounts/asm` already worked this way.
  - LiteSVM 0.18 starts at a recent mainnet slot instead of slot 0, so the
    `prop-amm` and `perpetual-futures` stale-price tests warp relative to the
    current slot.
  - `create-account/anchor`'s test reads the rent-exempt minimum from LiteSVM, which
    the program reads too, rather than the SDK's `Rent::default()`.
  - With anchor#4947 fixed, `pyth` and `order-book` build an IDL again. rc.2 needs
    `IdlType` on `pyth`'s vendored Pyth types and `IdlAccountType` in place of the
    removed `IdlBuild` on `order-book`'s slab types.
- `finance/managed-fund/anchor/app/src/idl/managed_fund.json` is regenerated with
  `anchor idl build` from rc.2. rc.2 no longer writes `pda` for accounts whose
  constraint names an explicit bump or an associated token, nor `address` for
  `swap_router_program`; the app passes every account explicitly with
  `accountsStrict`, so it uses neither, and `pnpm verify` and `pnpm typecheck`
  pass. `basics/cross-program-invocation/anchor/idls/lever.json` regenerates
  unchanged.
- The native token examples and the root workspace ask for `mpl-token-metadata`
  `5.1.2-alpha.2` rather than exactly `=5.1.2-alpha.2`: a range that starts at the
  pre-release still matches anchor-spl's exact pin. `finance/lending/quasar` asks
  for `quasar-svm` `0.1.0` rather than `=0.1.0`, since quasar-test pins it exactly.
  The resolved versions do not change.

### Added

- `basics/transaction-v1/anchor`: the Anchor v2 copy of the transaction v1 example.
- `solana-program-runtime = "~4.3"` and `solana-fee = "~4.3"` dev-dependencies in
  every Anchor v2 crate and in `cross-program-invocation/native`. LiteSVM 0.18.1
  asks for the Agave crates with `^4.3` ranges, so a fresh resolve picks Agave
  4.4.0, released 2026-10-28, which LiteSVM 0.18.1 does not compile against. These
  workspaces commit no lockfile, so every build resolves fresh. The two constraints
  hold the Agave crates at 4.3 until a LiteSVM release builds against 4.4.

### Removed

- The `solana-address = ">=2.6, <2.7"` pin from the Anchor v2 manifests. rc.1 was
  built against wincode 0.5 and solana-address 2.7 against 0.6; rc.2 is on 0.6 too.
  The three compression examples keep a direct `solana-address` dependency for its
  `borsh` feature.
- The Anchor v2 workflow's workaround for anchor#4947, which skipped IDL generation
  for nine projects whose enums rc.1 wrote into the IDL under the wrong key. rc.2
  carries the fix.

### Unchanged

- `tokens/token-extensions/transfer-hook/block-list/pinocchio` and
  `tools/shank-and-codama/native` stay on LiteSVM 0.13.1. Each is its own
  workspace, and each pins its test stack to the generation of its generated client.

## [2026-10-15] - Anchor v1 examples on Anchor 1.2.1

Anchor 1.2.1 is a patch release of the v1 line. Its one change is an opt-in
`solana-v4` feature on `anchor-lang` for building against the Solana v4 crates; no
example turns it on, so no program or test source changed.

### Changed

- All 57 `anchor-v1/` examples move `anchor-lang` and `anchor-spl` from `1.2.0` to
  `1.2.1`. Feature lists are unchanged.
- The Anchor v1 workflow installs and caches `anchor-cli 1.2.1` instead of `1.2.0`.
- Every `anchor-v1/` README, `CONTRIBUTING.md` and `docs/anchor-v2-migration.md`
  name 1.2.1 as the v1 CLI to install.

## [2026-10-15] - solana-kite 0.6.1

### Changed

- The Anchor v1 tests move from `solana-kite` 0.6.0 to 0.6.1, which builds
  `spl-token` and `spl-associated-token-account` with `no-entrypoint`. Under 0.6.0
  each defined an `entrypoint` symbol that could clash with the example program's
  when a test binary linked both, as `compression/cnft-vault`'s IDL build did.

### Removed

- The `spl-token` and `spl-associated-token-account` dev-dependencies the three
  compression examples named only to turn on `no-entrypoint` for kite's copies.

## [2026-10-08] - Anchor v1 tests send v1 transactions

Solana's v1 transaction format (SIMD-0385) activated on mainnet beta at epoch 1035
(15 September 2026). It raises the transaction size limit from 1,232 to 4,096 bytes
and moves the compute budget out of ComputeBudget instructions and into the message.
Programs need no change for it; the client that builds the transaction does.

### Changed

- Every Anchor v1 example's tests send v1 transactions, through `solana-kite` 0.6.0,
  whose senders and token, Token Extensions and transfer hook helpers all build v1.
  The manifests move from kite 0.5.0 to 0.6.0.
- A v1 transaction's unset limits are zero, not the legacy defaults, so kite 0.6
  sets the compute unit and loaded-accounts data size limits in every transaction it
  builds. Its senders and helpers take a new last argument,
  `compute_unit_limit: Option<u32>`, and every call here passes `None`: kite
  simulates the transaction and sends it with the compute units the simulation used.
- The six tests that build a transaction themselves (to read logs, measure compute
  units or read a program error code) build it with kite's
  `build_transaction_from_instructions` and `get_transaction_config`, with
  `MAX_COMPUTE_UNIT_LIMIT` from `solana-compute-budget`, and send it through LiteSVM.
  The three compression examples add kite for this, and turn on `no-entrypoint` for
  kite's `spl-token` and `spl-associated-token-account`, whose program entrypoints
  otherwise clash with the example program's when the test binary links. They,
  `hello-solana`, `options`
  and `order-book` no longer use `solana-message` or `solana-transaction` directly,
  and drop them from their manifests.

### Added

- `basics/transaction-v1/anchor-v1`: a program that stores a 3,000 byte document in
  one instruction, which only fits in a v1 transaction. Its tests measure the
  transaction against both size limits, set each config field themselves, and show
  that an unset field means zero rather than the default.

### Note

- Anchor v2 and Quasar tests still send legacy transactions: `anchor-v2-testing`
  pins LiteSVM 0.13.1 and `quasar-svm` is on a `solana-message` without the `v1`
  module. Both predate v1.

## [2026-10-04] - Escrow: the taker signs the terms

### Fixed

- `finance/escrow` (Anchor v2, Anchor v1, Quasar, native) let a maker switch
  an offer under a taker. The offer's address is its maker and `id`, so the
  maker could cancel and re-make the same `id` at worse terms while a
  taker's `take_offer` was in flight, and the transaction would trade at the
  new terms. `take_offer` now takes `minimum_token_a_out` and
  `maximum_token_b_in`, and refuses the take with the new `OfferTermsChanged`
  error before any token moves if the vault holds less token A or the offer
  wants more token B. Tested by `test_take_offer_rejects_switched_offer` and
  `test_take_offer_rejects_switched_offer_wanting_more_token_b` in each copy;
  the Kani model gains `proof_take_offer_honors_taker_terms`.

## [2026-10-03] - Managed Fund rejects wide-confidence prices

### Fixed

- `finance/managed-fund` (Anchor v2, Anchor v1, Quasar) ignored the
  confidence interval on its Pyth prices. `load_price` now rejects a price
  whose interval exceeds 1% of the price (`MAX_CONFIDENCE_BPS`, new
  `OracleConfidenceTooWide` error), so deposit and rebalance are refused while
  publishers disagree; withdraw reads no price and still pays out in kind.
  Tested by `test_wide_confidence_price_rejected` in each copy. The web apps'
  IDLs gain the error.

## [2026-10-03] - Fundraiser: `close_contributor` is `close_contribution`

### Changed

- `finance/fundraiser` (Anchor v2, Anchor v1, Quasar) renames the account that
  records one contributor's contributions from `Contributor` to
  `Contribution`, and its closing handler from `close_contributor` to
  `close_contribution`: the handler closes that account, not the contributor.
  The PDA seed prefix becomes `"contribution"`, the Fundraiser's
  `open_contributor_accounts` becomes `open_contributions`, and the
  `ContributorAccountsOpen` error becomes `ContributionsOpen`. No behavior
  changes.

## [2026-10-03] - Order book tests cover the costliest cancel

`cancel_order` finds an order's place in the tree by walking its side from the
best price down, so its cost grows with the number of resting orders. Both
Anchor copies gain `full_side_cancel_of_the_last_scanned_order_fits_the_default_budget`,
which fills the bid side to its 512 orders, cancels the bid the walk reaches
last, and checks it stays inside the default 200,000-unit instruction budget.
It measures 50,078 compute units in the Anchor v2 copy and 57,383 in the v1
copy. No program behavior changes.

## [2026-10-02] - Token Swap (Quasar): reserves live at PDAs of the pool

### Changed

- `finance/token-swap/quasar` creates `pool_a` and `pool_b` at PDAs of the
  pool (`[b"pool_a", pool_config]`, `[b"pool_b", pool_config]`) instead of at
  addresses the client chose, as the order book's Quasar version does for its
  vaults. Clients no longer pass the reserves to `initialize_pool`.

## [2026-10-02] - Token Swap (Quasar): reserves are bound to the pool

### Fixed

- `finance/token-swap/quasar` accepted any token accounts as `pool_a` and
  `pool_b` in `deposit_liquidity`, `withdraw_liquidity`, `swap_tokens` and
  `claim_admin_fees`, so a trader could price a swap from a token account of
  their own and drain the real reserve on the other side. `PoolConfig` now
  records both reserves and every handler checks them (`InvalidPoolVault`).
  The Anchor v1 and v2 versions already bound them as associated token
  accounts of the pool.
- `finance/token-swap/quasar`'s `swap_tokens` re-checks the invariant against
  the vault balances after its transfers, rather than against computed ones.

## [2026-10-01] - Managed Fund's video script is removed

### Removed

- `finance/managed-fund/VIDEO_SCRIPT.md`, the only video script in the
  repository. It narrated an older version of the program: an `invest`
  handler that no longer exists, whitelisting, idle USDC in the fund, and
  figures that no test checks. The `PRODUCT.md` files no longer list it, and
  `test_full_lifecycle`'s doc comment points at the book's Managed Fund
  chapter, which narrates the same figures.

## [2026-10-01] - Managed Fund: decimal-aware valuation and permissionless rebalancing

### Fixed

- `finance/managed-fund` valued every asset as if it had six decimals and a
  Pyth exponent of −8. It now reads each feed's exponent and records each
  mint's decimals, in Anchor v2, Anchor v1 and Quasar.

### Changed

- `finance/managed-fund`'s `rebalance` is permissionless and computes its own
  trade from oracle prices and target weights, once drift passes a threshold
  fixed at fund creation, so no caller, the manager included, can churn the
  fund. See the example's changelogs.

## [2026-09-28] - Token Fundraiser is renamed Fundraiser

Contributors to the fundraiser receive no token, only a refund if the target is
missed, so "Token Fundraiser" described something the program does not do.

### Changed

- `finance/token-fundraiser` is now `finance/fundraiser`, in Anchor v2, Anchor
  v1 and Quasar, with its Kani proofs. The Quasar crate is `quasar-fundraiser`
  and the proofs crate `fundraiser-kani-proofs`; the Anchor programs were
  already named `fundraiser`. Accounts, instruction handlers and behavior are
  unchanged.
- `README.md`, `llms.txt` and the example's READMEs say it was formerly Token
  Fundraiser, and `finance/token-fundraiser/README.md` points old links to the
  new location.

## [2026-09-28] - Vault Strategy is renamed Managed Fund

The example called Vault Strategy is a manager-run fund: investors deposit for
shares priced at net asset value, and a manager allocates the pool across a
basket of approved assets. Finance calls that a managed fund, the onchain
equivalent of a mutual fund. It is not an index fund, whose weights follow an
outside index with no manager choosing them. "Vault" also meant two things in
the example: the whole product, and the single-asset token accounts it owns.
Now it means only the token accounts.

### Changed

- `finance/vault-strategy` is now `finance/managed-fund`, in Anchor v2, Anchor
  v1 and Quasar, with its Kani proofs and web app. The program crate is
  `managed-fund` (library `managed_fund`; Quasar `quasar-managed-fund`), the
  `Strategy` account is `Fund`, `initialize_strategy` is `initialize_fund`, the
  `StrategyNotFullyAllocated` error is `FundNotFullyAllocated`, and the error
  enum `VaultError` is `FundError`. The fund PDA's seed is `"fund"` instead of
  `"strategy"`, so fund addresses change, and `initialize_fund` and `Fund`
  have new Anchor discriminators. The program IDs and the programs' behavior
  are unchanged, and every test passes under its new name.
- The web app's IDL, client and environment variables follow the rename
  (`VITE_STRATEGY_INDEX` is `VITE_FUND_INDEX`, `VITE_VAULT_PROGRAM_ID` is
  `VITE_FUND_PROGRAM_ID`).
- `README.md` and `llms.txt` list the example as Managed Fund and say it was
  formerly Vault Strategy, and each of its READMEs says so too, so a search for
  either name finds it. `finance/vault-strategy/README.md` stays behind as a
  pointer to the new location for anyone following an old link.

## [2026-09-25] - Anchor v1 is the current stable Anchor

The README described Anchor v2 as Anchor's current major version and Anchor v1
as a previous version on long-term support. Anchor v1 is the current stable
release (1.2.0) and Anchor v2 is a release candidate (2.0.0-rc.1), so the
documentation now says so.

### Changed

- `README.md` lists Anchor v1 first, as the current major version, and Anchor v2
  as the upcoming, unreleased rewrite. Every example's links and the CI badges
  follow the same order.
- The note at the top of every `anchor-v1/README.md` names 1.2.0 as the current
  stable Anchor release instead of an LTS line.
- `CONTRIBUTING.md` describes the two Anchor directories the same way, and
  `llms.txt` names Anchor 1.2 rather than 1.1.

## [2026-09-23] - The order book evicts its worst order when a side is full

A side of the order book refused every new resting order once it was full, so
anyone willing to lock the minimum order size and pay rent for each slot could
fill a side with orders far from the spread and keep every new order on that
side out for as long as they liked. The market authority had no remedy, and
the market PDA's seeds are the two mints, so the pair could not move to a new
market. Now an order that beats a full side's worst price evicts that order
and rests in its place. The evicted order is refunded through its owner's
unsettled balance, exactly as `cancel_order` refunds it, and stamped
`Cancelled`. An order that does not beat the worst price still gets
`OrderBookFull`. The caller passes the worst order and its owner's
`MarketUser` after the maker pairs, or only the order when it is their own.
The capacity was also misstated: a side holds 512 orders, not 1024, because
every order after the first adds a leaf and an inner node to the side's
1024-node tree. All three variants (Anchor v2, Anchor v1, Quasar) change,
with the same five tests in each.

## [2026-09-23] - Anchor v1 copies match their v2 counterparts where the version allows

A scan of every `anchor/` and `anchor-v1/` pair, comparing function names,
error variants, account fields, constants and seeds, and listing every v2
program commit since July that left its v1 copy untouched, found these
differences that the Anchor version does not force:

- The transfer-hook `counter` and `account-data-as-seed` v1 copies still had
  the bug v2 fixed in August: the hook computed the new transfer count and
  dropped it, because `counter_account` was not `mut`, so the count read one
  after every transfer. Both now write the count back and report an overflow
  with the new `CounterOverflow` error instead of `AmountTooBig`, and each
  test reads the counter back after the hooked transfer.
- Interest-bearing (v1): `check_mint_data` becomes `check_rate_authority`
  with v2's signature, taking the parsed `InterestBearingConfig`. The
  handlers read the extension with anchor-spl's `get_mint_extension_data`.
- Account fields that v2 declares `pub` are `pub` in the v1 copies of
  account-data, checking-accounts, program-derived-addresses, rent,
  transfer-sol and nft-operations.
- Order book (v1): `OrderTreeRoot` derives `Default` like the v2 copy,
  replacing a hand-written impl.

What the scan still reports is forced by the Anchor version: v2's
transfer-hook `entrypoint` fallback, the local session-token reader that
replaces the v1-only `session-keys` crate, the `last_restart_slot` syscall
wrapper (the v1 copies make the same restart check through the sysvar), the
wincode span in rent, zero-copy padding, the Pyth account traits, and the
betting market's borrow-release helper.

## [2026-09-23] - Order book tests cover the deepest critbit path

A critbit tree does not rebalance, so asks at doubling prices stretch the path
to the best ask by one level each, up to 64 levels from the price half of the
128-bit key. Both Anchor copies of the order book gain two tests:
`doubling_prices_build_the_deepest_path_prices_allow` builds that path and reads
its depth from the account, and
`deepest_path_adds_little_compute_to_insert_fill_and_cancel` checks that
inserting, filling, and canceling at the bottom of it each cost less than 15,000
compute units more than on a shallow book, and stay inside the default
200,000-unit instruction budget. The README no longer says the tree stays
shallow whatever order keys arrive in, or that Phoenix uses the same structure
(it uses a red-black tree). No program behavior changes.

## [2026-09-23] - Finance examples point their production oracle path at Pyth

The oracle network that the lending, perpetual futures and prop AMM examples
modeled their price feeds on has shut down. The perpetual futures and prop AMM
mock oracle program is now `mock-price-feed` in both Anchor variants, with the
same program ID, instructions and account layout. Every production-path comment
and README in the three examples, across Anchor v2, Anchor v1 and Quasar, now
points at a Pyth `PriceUpdateV2` account, which `basics/pyth` reads. No program
behavior changes.

## [2026-09-23] - The token fundraiser and order book Anchor v1 copies catch up

Under the old rule that `anchor-v1/` copies were frozen, two v1 copies were
left behind by changes to their v2 counterparts. Now that the copies track
each other, both are ported.

- Token fundraiser (Anchor v1): `close_contributor` and the
  `FundraiserStillOpen` error, so a contributor to a successful raise can take
  back their Contributor account's rent. Same two tests as the v2 copy.
- Order book (Anchor v1): the base, quote, and fee vaults are PDAs of the
  market at `["base_vault", market]`, `["quote_vault", market]` and
  `["fee_vault", market]`, so a client derives them instead of generating and
  signing with three extra keys. The tests derive them too.

## [2026-09-23] - Anchor v1 copies track their Anchor v2 counterparts

CONTRIBUTING.md described each `anchor-v1/` copy as a frozen snapshot that
changed only to keep its build green. Several v2 examples have since gained
behavior their v1 copies lack, so a reader on the v1 LTS line was learning a
different program from the one the v2 copy and the book describe.

- CONTRIBUTING.md now says a change to what an example does goes into both
  copies, and the copies differ only where the Anchor version forces it.
- The betting market's Anchor v1 copy gains the draft state and betting close
  time from the v2 copy: `open_betting`, `betting_closes_at`, the
  `EventNotDraft`, `NotEnoughOutcomes`, `CloseTimeInPast`, `BettingClosed` and
  `BettingStillOpen` errors, a draft-or-open `cancel_event`, and the same new
  tests.

## [2026-09-22] - Lending interest and perpetual futures funding accrue by the wall clock

Both programs accrued over elapsed slots, so a rate quoted per year or per
hour depended on a guess at the slot length. The lending reserve's
`slots_per_year` default assumed 400 ms slots and charged twice the advertised
APR once the network moved to 200 ms. Interest and funding now accrue for the
seconds between the Clock's `unix_timestamp` and a stored
`last_accrual_timestamp` (lending) or `last_funding_timestamp` (perpetual
futures). `slots_per_year` is removed from `ReserveConfig`, and
`funding_rate_per_slot` is now `funding_rate_per_second`. A timestamp at or
before the stored one accrues nothing. In the Anchor variants,
`update_reserve_config` now accrues at the old curve before storing a new one;
the Quasar lending variant drops its `update_slots_per_year` instruction.
Price freshness is still counted in slots. All three variants (Anchor v2,
Anchor v1, Quasar) of both programs change.

## [2026-09-22] - Betting market events have a draft state and a close time

The betting market locked its outcome list implicitly, by refusing
`add_outcome` once `total_pool` was nonzero. Anyone could bet one minor unit on
a half-built market to freeze it with a single outcome, and the admin's
`add_outcome` and the first bet could land in either order in the same slot.
Nothing stopped bets between the real-world result and settlement, either:
`place_bet` accepted stakes until `settle_event` ran.

- Events start as `Draft`. `add_outcome` works only on a draft (else the new
  `EventNotDraft`, which replaces `BettingAlreadyStarted`), and a new admin
  handler, `open_betting`, moves a draft with at least two outcomes (else
  `NotEnoughOutcomes`) to `Open`. `place_bet` on a draft fails with
  `EventNotOpen`, so the outcome list is final before any money can arrive.
- `initialize_event` takes a `betting_closes_at` timestamp, which must be in the
  future (else `CloseTimeInPast`) and is stored on the event. `place_bet`
  requires `now < betting_closes_at` (else `BettingClosed`) and `settle_event`
  requires `now >= betting_closes_at` (else `BettingStillOpen`).
- `cancel_event` accepts a draft as well as an open event.
- Changed in the Anchor v2 and Quasar ports, with new tests for each rule, and
  two new Kani proofs: the betting and settlement windows partition time, and a
  lifecycle model in which the outcome list never changes once money is in the
  pool. The Anchor v1 port is a frozen snapshot and does not change.

## [2026-09-22] - The first-deposit minimum is counted in every share divisor

The token swap and perpetual futures examples both withhold a minimum from the
first deposit's LP shares, but only one side of their share math counted it.

- Token swap: `withdraw_liquidity` divided by `lp_supply + MINIMUM_LIQUIDITY`,
  but `deposit_liquidity` minted later deposits against the bare `lp_supply`.
  Every later depositor was minted slightly fewer LP tokens than they could
  redeem; a donation to the vaults as large as a victim's deposit, rather than
  101 times it, rounded that deposit down; and once every LP token was burned
  the pool could never take a deposit again, since the floor's reserves stayed
  behind with a supply of zero to divide by. Later deposits now divide by
  `lp_supply + MINIMUM_LIQUIDITY` as well, in all three ports.
- Perpetual futures: `add_liquidity` withheld 1,000 shares from the first
  deposit but both `add_liquidity` and `remove_liquidity` divided by the bare
  share supply, so the withheld value belonged to the share holders pro rata
  and locked nothing. Shares are priced against `Pool.liquidity` rather than
  the vault balance, so a direct donation moves nothing, but a provider who is
  also the pool's only trader can grow `liquidity` with their own funding
  payments. A new test does exactly that: the attacker opens the pool with one
  share, pays about 1,000 USDC of funding into it, and against the old program
  withdraws about 1,500 USDC after a victim deposits. Both handlers now divide
  by the share supply plus `MINIMUM_LIQUIDITY`, and a pool whose providers have
  all left prices the next deposit against the locked slice instead of
  bootstrapping it, in all three ports.
- The token swap's Kani crate models the deposit formula and proves a deposit
  followed by a withdrawal returns at most the deposit and loses less than one
  LP token's worth, a bound the bare-supply formula fails.
- The Anchor v1 ports take the same fixes, since they correct share
  accounting rather than add features.

## [2026-09-22] - Vault strategy ignores donations

The vault strategy valued itself and paid withdrawals from its vaults' token
balances, and anyone can transfer tokens into a vault. A dust-sized first
deposit followed by a donation could price one share above the next deposit
and round it down to zero shares: the first-depositor inflation attack.

- `finance/vault-strategy` (Anchor v2, Anchor v1 and Quasar) records what the
  strategy holds, `usdc_holdings` and `asset_holdings`, updated by `deposit`,
  `withdraw` and `rebalance` with what each transfer actually moved, and prices
  shares and pays withdrawals from those records. Donated tokens are outside
  the fund, and `rebalance` can neither sell nor spend them
  (`InsufficientHoldings`), as the lending example already ignores donations.
- A deposit so small that a swap returns none of its asset is rejected with
  `DepositTooSmall`; it would otherwise mint shares against a fund worth
  nothing and make every later deposit divide by zero.
- Tests in all three ports run the attack, the Kani crate proves recorded
  holdings never exceed vault balances and that a donation cannot dilute the
  next deposit, and the web apps read the recorded holdings.

## [2026-09-22] - Vault strategy rejects prices from before a cluster restart

The vault strategy checks Pyth freshness in seconds. Under Alpenglow each
leader sets the Clock's `unix_timestamp`, which may advance by at most twice
the slot time elapsed since the parent block, so after a halt the timestamp
trails real time and catches up gradually, and a price published just before
a multi-hour halt still passes the 60-second check.

- `finance/vault-strategy` (Anchor v2, Anchor v1 and Quasar) reads each Pyth
  update's `posted_slot` and rejects it when it is at or before the
  `LastRestartSlot` sysvar's slot, with the new `PricePredatesRestart` error,
  as the lending, prop-amm and perpetual-futures examples already do. Tests,
  READMEs, PRODUCT.md files, the web apps' IDLs and changelogs follow.

## [2026-09-22] - The order book's vaults are market PDAs

The order book created its base, quote, and fee vaults at public keys the client
generated, so a client had to generate and sign with three extra keys to open
a market, and nothing but the market's record said where its tokens were.

- The order book's Anchor v2 and Quasar ports create all three vaults as PDAs
  of the market, at `["base_vault", market]`, `["quote_vault", market]` and
  `["fee_vault", market]`, with the market as their authority, the same shape
  the options and prop AMM vaults already have. The stored-address checks
  that stop the fee vault being passed as the quote vault are unchanged. The
  order book itself stays client-allocated, since at about 180 KB it is too
  large for the program to create. Tests, READMEs, and changelogs follow. The
  Anchor v1 port is a frozen snapshot and does not change.

## [2026-09-22] - Anchor v2 CI no longer starts a validator for LiteSVM-only projects

Surfpool 1.6, which the Anchor v2 workflow installs as `latest`, deploys each
program at startup through a runbook that reads `target/idl/<program>.json`.
The nine projects built with `--no-idl` (the anchor#4947 workaround) have no
IDL, so `anchor test` died with `Surfpool startup failed: Runbook execution
failed` before any test ran, turning main's Anchor v2 runs red.

- `anchor test` runs with `--skip-local-validator` for exactly those nine
  projects. Each one's Anchor.toml runs `cargo test` against LiteSVM, so none
  of them ever used the validator. Every other project is tested as before.

## [2026-09-14] - Token fundraiser contributors can close their accounts

A successful raise exits through `check_contributions`, which closes the vault
and the fundraiser account but cannot reach the contributor accounts: there is
one per contributor and the claim carries none of them. Their only other
closer, `refund`, runs only on a failed raise, so every contributor to a
successful raise held their rent in an account nothing could close.

- The token fundraiser gains `close_contributor` in its Anchor v2 and Quasar
  ports: a contributor closes their own contributor account once the
  fundraiser is gone, and the rent comes back. The one check is that the
  passed fundraiser account is not owned by the program, else the new
  `FundraiserStillOpen` error, so a live contribution still closes only
  through `refund`. Tests, READMEs, and changelogs follow. The Anchor v1 port
  is a frozen snapshot and does not change.

## [2026-09-10] - Market and pool accounts own their vaults

Five finance examples kept a dataless "authority" PDA beside their state
account, existing only to own the vaults and mints and to sign for them: the
token swap, the prop AMM, the perpetual futures pool, the options venue, and the
vault strategy's mock swap router. A program-owned data account signs with its
own seeds just as well, as the escrow's offer account already does, and its
seeds never change however its data does, so the extra account bought nothing
but one more account per instruction and one more stored bump.

- The pool config, market, pool, and router config now own their vaults and
  mints directly and sign with their own seeds, in every port: Anchor v2,
  Anchor v1, and Quasar. The token swap's reserves are now associated token
  accounts of the pool config, so their addresses changed; the vault strategy's
  web app derives the router treasury from the router config.
- Each affected port's tests assert the new ownership, and its README and
  changelog follow.
- Pre-existing formatting drift and clippy findings in the prop AMM and token
  swap v1 and Quasar ports were fixed so the gates pass.

## [2026-09-08] - Anchor v1 examples on Anchor 1.2.0

Anchor 1.2.0 is the current release of the v1 line. Every `anchor-v1/` example now
builds against it. No program source changed: 1.2.0 has no breaking changes, and
nothing here calls the two functions it deprecates (`cpi_guard_enable` and
`cpi_guard_disable`). The test stack had to move, though, because the new
`anchor-lang` cannot share a dependency graph with the old LiteSVM.

### Changed

- All 56 `anchor-v1/` examples move `anchor-lang` and `anchor-spl` from `1.1.2` to
  `1.2.0`. Feature lists (`init-if-needed`, `metadata`, `token_2022`, ...) are
  unchanged.
- Their tests move from `litesvm 0.13.1` to `litesvm 0.16.0` (Agave 4.2), and the
  test-only crates that must stay in step with LiteSVM move to their 4.x lines:
  `solana-transaction 4.1.5`, `solana-message 4.2.4`, `solana-account 4.3.0`. The
  55 examples that test through `solana-kite` move to `solana-kite 0.5.0`, the
  release that makes the same LiteSVM bump. The reason: `anchor-lang 1.2.0` requires
  `solana-loader-v3-interface ^6.1.1`, which requires `solana-instruction ^3.3.0`,
  while `litesvm 0.13.1` pins `solana-instruction = "=3.2.0"`. Cargo cannot satisfy
  both, and `solana-kite 0.4.0` pins `litesvm 0.13.1`, so the whole test stack moves
  together.
- Three tests warp to a slot relative to the current one instead of an absolute
  slot: `test_stale_price_rejected` and `test_funding_charged_to_long` in
  `perpetual-futures`, and `test_swap_rejects_stale_price` in `prop-amm`. LiteSVM
  0.14 and later start the clock at a mainnet-like slot rather than zero, so a
  warp to slot 200 or 10,000 moved time backwards and the price under test never
  went stale. Every other test in the tree already warped relative to the current
  slot. No other test source changed.
- The Anchor v1 workflow installs and caches `anchor-cli 1.2.0` instead of `1.1.2`.
  Everything else about the job is as before: the CLI still comes from crates.io
  with `--locked`, the Solana CLI is still 3.1.14, and project discovery is
  unchanged.
- Every `anchor-v1/` README, `CONTRIBUTING.md` and `docs/anchor-v2-migration.md`
  name 1.2.0 as the v1 CLI to install.

### Note

- `anchor-cli 1.2.0` builds with `--tools-version v1.57 --arch v3` by default, where
  1.1.2 passed `--tools-version v1.52` and left the architecture at `cargo
  build-sbf`'s default. The v1 programs are therefore now SBPF v3 binaries built with
  platform-tools v1.57. `ANCHOR_BUILD_SBF_ARCH` overrides the architecture if that
  ever needs to change.

## [2026-09-04] - Options venue example

### Added

- `finance/options`: a fully collateralized, physically settled options venue,
  in Anchor v2, Anchor v1, and Quasar, with a Kani proof crate. A writer posts
  the whole obligation (the underlying for a call, the strike in the quote token
  for a put) and lists an option at a premium; a buyer pays the premium and becomes
  the holder; the holder may exercise before expiry; after expiry the writer
  reclaims the collateral. Eight instruction handlers (`initialize_market`,
  `write_option`, `buy_option`, `cancel_option`, `exercise_option`,
  `collect_proceeds`, `reclaim_collateral`, `collect_fees`). Every settlement
  amount is a product of two of the option's integers, so there is no division and
  no rounding in settlement; the venue's fee on each premium is the only floor.
  The market account keeps a ledger of what each vault owes, asserted against
  the vault balances after every transfer, and the proof crate walks every path
  through an option's life and shows the ledger returns to zero. No oracle: physical
  settlement moves the tokens themselves, so the program never has to know the
  price. Each option is one account, bought and exercised as a whole.
- The Anchor v2 copy joins the `--no-idl` list in `.github/workflows/anchor.yml`
  (anchor#4947: its `OptionKind` and `OptionStatus` enums reach the IDL) and the
  root Cargo workspace; the proof crate joins both matrices in
  `.github/workflows/kani.yml`.

## [2026-08-21] - Anchor v1 kept alongside Anchor v2

Anchor v1 is expected to stay on long-term support, and many deployed programs
will stay with it. Both versions of every Anchor example now ship, each built and
tested by its own CI job.

### Added

- Every one of the 55 Anchor examples gains a sibling `anchor-v1/` directory
  holding the example exactly as it stood before the v2 port, restored from
  `94abbea`, the last commit on `main` before that merge. 864 files. The 17
  third-party `.so` test fixtures are byte-identical to the ones already tracked
  under `anchor/`, so git stores one copy and the tree grows by ~2.3 MB of text.
- `.github/workflows/anchor-v1.yml` builds and tests them on Anchor 1.1.2,
  installed through avm. It is the workflow as it stood at `94abbea`, with
  project discovery changed to `find -type d -name "anchor-v1"`. The v2-only IDL
  workaround (`anchor#4947`, enum variants) is not carried over: that bug does not
  exist in 1.1.2, so v1 builds generate IDLs normally.

### Changed

- The `Anchor` workflow is now `Anchor v2`, so the two checks read as a pair. Its
  filename, triggers and `find -type d -name "anchor"` discovery are unchanged.
  Both workflows match a directory name exactly, so neither can ever see the
  other's projects.
- Both Anchor workflows install the CLI from crates.io (`cargo install anchor-cli
  --version <v> --locked`). The v1 job started out installing avm from the tip of
  anchor's `main` branch, which meant what CI installed drifted with whatever landed
  there; 1.1.2 is an ordinary published release, so it comes from the registry like
  2.0.0-rc.1 does.
- Both Anchor workflows now run weekly (v2 Mondays 03:00 UTC, v1 05:00 UTC). The
  analyze step has always treated a scheduled run as "build everything", but nothing
  declared a schedule, so that path had never executed. It is worth having because no
  Anchor project commits a `Cargo.lock` and Dependabot only covers the root workspace,
  so dependency drift in either tree is otherwise invisible until an unrelated pull
  request happens to touch it.
- The two workflows no longer report colliding check names. Both declared jobs called
  `changes`, `summary` and `build-and-test-group-N`; the v1 job names are now
  `changes (Anchor v1)`, `anchor-v1-group-N` and `summary (Anchor v1)`.
- Every Anchor example README now names the CLI its commands need, on both sides:
  `anchor/` pages say Anchor v2 and `anchor-v1/` pages say Anchor v1. A bare
  `anchor build` was unambiguous while the repository had one Anchor and is not
  any more. `README.md` and `CONTRIBUTING.md`, which sit above both, show both.

### Note

- The `anchor-v1/` crates are not members of the root Cargo workspace and cannot
  be: they carry the same package names as their `anchor/` siblings. `cargo fmt`
  and `cargo clippy` therefore do not see them, and the Anchor v1 workflow is what
  keeps them honest. They also have no committed `Cargo.lock` (`.gitignore` ignores
  `**/*/Cargo.lock`), so their transitive dependencies resolve fresh on each run and
  can break without anyone touching the directory.

## [2026-08-16] - Every Anchor example on Anchor v2.0.0-rc.1

All 55 Anchor examples build and pass their tests on 2.0.0-rc.1 (304 tests),
and `cargo fmt --check` and `cargo clippy -- -D warnings` are clean.

### Changed

- The remaining 39 Anchor examples, all of `tokens/`, `finance/` and
  `compression/`, now build against `anchor-lang` 2.0.0-rc.1, joining the
  `basics/` examples ported below. `.github/workflows/anchor.yml` installs
  2.0.0-rc.1, since `anchor build` under a v2 CLI will not build v1 programs.
- `docs/anchor-v2-migration.md` collects every difference the port ran into,
  ordered by how often it bites. The rules the compiler will not catch for you
  are called out: borrows held across CPIs, `Box`'s missing `cpi_handle_mut`
  forwarding, and hand-built read-only handles over a live data account.
- `has_one` is deprecated in v2 and this repository's `rust.yml` runs
  `cargo clippy -- -D warnings`, so every one of the 161 uses across 66 files
  in the Anchor programs moves to the `address` constraint on the sibling field
  it named. The Quasar crates keep `has_one`, which is still current there.
- The seven `transfer-hook` examples supply their own entrypoint. v2's
  `#[program(interface, ...)]` generates a CPI client and no dispatch, so the
  program declared that way builds to a ~900-byte object with no `entrypoint`
  crate has no entrypoint symbol, while an executable `#[program]` limits
  byte, which the transfer-hook interface's eight-byte values cannot use. Each
  crate now builds with `no-entrypoint`, so anchor exports its dispatch as
  `__anchor_dispatch`, and `src/entrypoint.rs` maps the interface
  discriminators onto handlers before delegating.
- `tokens/pda-mint-authority` and `tokens/token-extensions/cpi-guard` build
  their PDA by hand (`create_account` plus `initialize_mint2` /
  `initialize_account3`). Both examples exist to show an account that is its own
  authority, and a v2 SPL `init` constraint cannot name the account being
  initialized.
- `finance/order-book` keeps its ~180 KB zero-copy critbit book zero-copy: v2's
  `Account<T>` derefs straight to `T`, so `load_init` / `load_mut` simply go
  away rather than the state converting to borsh.
- Tests that asserted on an Anchor error *name* now assert on the numeric custom
  code (the `#[error_code]` discriminant plus the default 6000 offset). v2 does
  not log variant names, so the old assertions could never match.

### Removed

- `tokens/token-extensions/nft-meta-data-pointer` no longer depends on
  `session-keys`. That crate is Anchor v1 only: its `Session` derive requires
  `Option<Account<'info, SessionToken>>`, and `SessionToken` is not `Pod`, so
  v2's zero-copy `Account<T>` cannot hold it either. The program reads the
  session-token account layout itself (`src/session.rs`), checking owner,
  discriminator and PDA, and spells out the `#[session_auth_or]` fallback in the
  handler, so the gasless-session lesson and its security warning both survive.

## [2026-08-13] - Anchor examples in `basics/` move to Anchor v2.0.0-rc.1

### Changed

- Every Anchor example under `basics/` now builds against `anchor-lang`
  2.0.0-rc.1. v2 is a ground-up rewrite rather than a version bump: the crate is
  `no_std` and built on pinocchio, so handlers take `&mut Context<T>`, the
  `<'info>` lifetime disappears from `#[derive(Accounts)]` structs and account
  wrappers, `Pubkey` becomes `Address`, `.to_account_info()` becomes
  `.cpi_handle_mut()` / `.cpi_handle()`, and `.key()` becomes `.address()`.
- `#[account]` is now zero-copy and requires a `Pod` layout. State holding
  `String` or `Vec` moves to `#[account(borsh)]` plus `BorshAccount<T>`
  (`account-data`, `close-account`, `favorites`, `realloc`, `pyth`); state that
  is already fixed-layout keeps the zero-copy default but must carry explicit
  padding (`program-derived-addresses`) and cannot use `bool`
  (`cross-program-invocation` uses `PodBool`).
- Instruction data is wincode-encoded rather than borsh. The `#[program]` macro
  expands to `wincode` paths, so every program crate takes a direct `wincode`
  dependency. `BorshConfig` keeps the wire format byte-identical to borsh, so
  the checked-in account layouts and the tests that decode them with borsh are
  unaffected.
- The only edit most LiteSVM tests needed: v2's `solana_program` compat shim has
  no `system_program` submodule (the real module is at the crate root and
  exposes `ID`, not `id()`) and no `pubkey::Pubkey` unless the `compat` feature
  is on (`anchor_lang::Address` is the same 32-byte type).

### Fixed

- Anchor programs that put an `Address` in serialized state pin
  `solana-address = ">=2.6, <2.7"`. anchor-lang 2.0.0-rc.1 is built against
  wincode 0.5, but solana-address 2.7 moved to wincode 0.6; with both in the
  graph, `Address`'s wincode impls belong to the version the `#[account(borsh)]`
  derive is not using, and every `SchemaRead` / `SchemaWrite` bound fails. This
  is the same class of split that the zeropod/quasar-lang pin below addresses.

## [2026-08-04] - Oracle readers reject prices from before a cluster restart

### Added

- The three oracle-priced finance examples (`finance/lending`, `finance/prop-amm`, `finance/perpetual-futures`, Anchor and Quasar variants) now reject an oracle price stamped at or before the `LastRestartSlot` sysvar's slot, with a dedicated error (`PricePredatesRestart` / `PRICE_PREDATES_RESTART`) and a test per variant. A cluster halt stops the slot count but not the wall clock, so after a restart a feed can pass a slot-measured staleness bound while its price is hours old; the market pauses valuation until the publisher posts again. quasar-lang ships no LastRestartSlot sysvar, so each Quasar variant declares the 8-byte layout in `src/last_restart.rs` and reads it via `sol_get_sysvar`.

### Fixed

- The three Quasar variants pin `zeropod = "=0.3.3"`: zeropod 0.3.4 moved to wincode 0.5 while quasar-lang's pinned rev stays on wincode 0.4, so any fresh resolve (these projects commit no lockfile) split the graph across two wincode versions and failed every `Pod*` trait bound.

## [2026-07-23] - Metadata examples on Quasar 0.1.0 (vendored quasar-metadata)

### Added

- `tokens/quasar-metadata`: a vendored copy of the `quasar-metadata` crate from blueshift-gg/quasar rev `623bb70f` (the last revision that shipped it), adapted to compile against the 0.1.0 `quasar-lang` API (`RentAccess` type parameter on `AccountInit::init`, `try_find_program_address` rename, `Seed` import from `quasar_lang::cpi`, `unsafe` `set_data_len`). Upstream removed the crate before 0.1.0 with no replacement; vendoring it lets the Metaplex-metadata examples ride the same release pin as everything else. Provenance and local changes are documented in the crate's README and CHANGELOG.

### Changed

- `tokens/token-minter`, `tokens/nft-minter`, and `tokens/nft-operations` now migrate to the 0.1.0-release pin (`be60fca`) like every other example, depending on the vendored crate via `quasar-metadata = { path = "../quasar-metadata" }`. This supersedes the previous day's "not migrated" limitation: all 53 Quasar examples are now on 0.1.0.
- `quasar.yml` drops the `legacy-metadata-examples` job and `.github/.ghaignore` is empty again — the whole matrix builds with the one 0.1.0 CLI.

## [2026-07-22] - Quasar 0.1.0

### Changed

- Migrated 50 of the 53 Quasar examples to the Quasar `0.1.0-release` line, pinned by rev (`be60fca`) because crates.io still hosts `0.0.0` placeholders for `quasar-lang`/`quasar-cli`. Per project: `quasar-lang`/`quasar-spl` repinned (the four previously floating examples — `basics/pyth` and the three `compression` examples — are now pinned too); `Quasar.toml` rewritten to the 0.1.0 schema (`[testing] command`, `[clients] targets`; the old `[toolchain]`/`testing.language`/`testing.rust`/`clients.languages` keys are hard errors in 0.1.0); the `idl-build` feature and `"lib"` crate-type added for the new IDL build; and tests fully rewritten from the direct QuasarSVM harness (`QuasarSvm::new().with_program(...)`, `include_bytes!`, `assert_success`) to the new `quasar-test` fixture harness (`#[quasar_test]`, `Wallet`/`Mint`/`TokenAccount` fixtures, `crate::cpi` instruction builders, `Outcome` assertions). The standalone `quasar-svm` git dev-dependency is gone — `quasar-test` pulls the published `quasar-svm 0.1.0` from crates.io — and generated-client path dev-dependencies were dropped in favor of `crate::cpi` (a path dev-dependency to a not-yet-generated crate now breaks the required `cargo generate-lockfile`).
- `quasar.yml` CI installs the 0.1.0 CLI (`--rev be60fca`), runs `cargo generate-lockfile` before `quasar build` (the 0.1.0 IDL step runs `cargo metadata --locked`), and builds the three unmigrated examples in a separate `legacy-metadata-examples` job with the pre-0.1.0 CLI.
- Compute-unit assertions were dropped from the migrated tests pending recalibration under 0.1.0 (correct values are unknowable until the suite first runs on the new line).

### Known limitations

- `tokens/token-minter`, `tokens/nft-minter`, and `tokens/nft-operations` stay on the pre-0.1.0 pins (quasar `623bb70` / quasar-svm `cb7565d`): they depend on `quasar-metadata`, which was removed upstream before 0.1.0 with no replacement. They are listed in `.github/.ghaignore` and built by the legacy CI job.

## [2026-07-11] - Discoverability and FAQ pass

### Fixed

- Quasar CI broke repo-wide when `quasar-svm`'s HEAD (`c63afd2`, "sbpf v3") moved to `solana-program-runtime` 4.1 / `solana-address` 2.6, which cannot co-resolve with the pinned `quasar-lang` rev `623bb70` (needs `solana-address` <2.6). Pinned `quasar-svm` to `cb7565d` (the last rev before the bump) in every Quasar example that pins `quasar-lang`, matching the pin `prop-amm` already carried. `basics/pyth` and the three `compression` Quasar examples float both dependencies and are left as-is.

### Added

- FAQ sections, written as the questions people actually ask, in the root README and every finance example's `anchor/` README.
- `llms.txt` at the repository root: a summary and link manifest for LLM crawlers and answer engines.
- `docs/example-readme-template.md`, the example-README template that `CONTRIBUTING.md` referenced but which did not exist. It documents the H1 convention and the definition-first opener.

### Changed

- Every finance example README now titles itself `# Solana <Example> (<Framework>)` (e.g. `# Solana Escrow (Anchor)`) and opens with a self-contained definition that names Solana, so each example page stands alone in search results.
- The root README states its toolchain currency explicitly (Anchor 1.1, LiteSVM, July 2026) with a pointer to this changelog.
- `CONTRIBUTING.md` style rules now include the README H1 naming convention and the no-em-dash rule.

## [2026-07-10] - Failed fundraisers can be retired

### Added

- `token-fundraiser` (Anchor): a `close_fundraiser` instruction handler. The Fundraiser PDA is derived from the maker's key alone, so a failed raise used to lock its maker out of ever raising again. The maker can now retire a failed fundraiser (after the deadline, target missed, all contributions refunded), sweeping any direct vault donations to themselves and recovering both rent deposits, then initialize a fresh fundraiser. New error variant `RefundsOutstanding`.
- `token-fundraiser` (Anchor): tests for both contribution caps (`test_contribute_above_cap_fails`, `test_cumulative_contributions_above_cap_fail`) and for every branch of the close path (before deadline, target met, refunds outstanding, donation sweep, and close-then-raise-again).

## [2026-06-30] - Anchor 1.1.2

### Changed

- Upgraded every Anchor program from `anchor-lang`/`anchor-spl` `1.0.0` to the latest stable `1.1.2`, and bumped the Anchor CLI used by `anchor.yml` CI to match (`anchor-version: 1.1.2`).

### Fixed

- `anchor.yml` built no projects when `.ghaignore` was empty: `find … | grep -vE "$ignore_pattern"` treated the empty pattern as "match everything" and dropped the whole list, so the workflow passed without building anything. Guarded the filter (as `native.yml`, `pinocchio.yml` and `solana-asm.yml` already do).
- `vault-strategy` and `perpetual-futures` LiteSVM tests loaded their sibling mock program's `.so` with `include_bytes!`, which is evaluated at compile time. Anchor's IDL build compiles the tests before that sibling `.so` is built, so the build failed. They now read the sibling `.so` at runtime with `std::fs::read`, matching the existing `cross-program-invocation/hand` test.

## [2026-06-12] - Rust + LiteSVM tests everywhere

### Changed

- All native, Pinocchio, and ASM examples are now tested exclusively with Rust + LiteSVM. The web3.js v1 / solana-bankrun / ts-mocha TypeScript test suites (which duplicated existing Rust tests) were removed, along with their `package.json`, `pnpm-lock.yaml`, and `tsconfig.json` files and the `ts/` client directories.
- Rust tests now load the program binary from the workspace `target/deploy/` (built with `cargo build-sbf --manifest-path=./program/Cargo.toml`) instead of per-project `tests/fixtures` directories. Committed foreign-program fixtures (e.g. `mpl_token_metadata.so`) stay where they were.
- ASM examples standardized on `sbpf build`'s default `deploy/` output directory; their inline LiteSVM tests load from there.
- `tools/shank-and-codama` now generates a Rust client (`@codama/renderers-rust`) instead of a TypeScript one, wrapped in the `car-rental-service-client` crate, and its tests are Rust + LiteSVM under `program/tests/`.
- `transfer-hook/block-list` gained a Rust + LiteSVM lifecycle test (`program/tests/`) driving the program through its Codama-generated Rust SDK; the mocha/web3.js test was removed. Its `package.json` now only covers SDK generation.
- CI (`native.yml`, `pinocchio.yml`, `solana-asm.yml`) no longer installs Node/pnpm; it builds with `cargo build-sbf` (or `sbpf build`) and tests with `cargo test`.

### Added

- `basics/hello-solana/pinocchio` Rust + LiteSVM test (it previously had only a TypeScript test).

## [2026-04-08] - Quicknode fork modernization (Mike MacCana)

Mike MacCana led the Quicknode fork of the [Solana Foundation program examples](https://github.com/solana-developers/program-examples) from late 2025. The first commits on this repository lineage are dated **8 April 2026**; the summary below covers that work through the initial merge.

### What changed (high level)

**Toolchain and frameworks.** The tree had accumulated examples from several years of Solana development (including Anchor releases going back to the ~0.26 era in 2022 and many intermediate versions). The fork brought the Anchor examples up to **Anchor 1.0.0** stable (from 1.0.0-rc.5), refreshed Agave/Solana CLI pins, standardized on **pnpm**, and added parallel implementations in **[Quasar](https://quasar-lang.com/docs)**, **Pinocchio**, **Native Rust**, and **ASM** where applicable. Token-2022 examples were renamed to **`token-extensions`**.

**Testing.** Replaced the old pattern of local validators, Bankrun, and scattered TypeScript `anchor test` flows with **LiteSVM in-process tests** for most Anchor programs - matching current Anchor defaults (`cargo test` wired through `Anchor.toml` / `pnpm test`). Fixed broken or flaky tests across Native, Pinocchio, and Anchor; added missing harnesses (e.g. block-list Pinocchio). CI was reworked for a repo this size: path filtering, caching, matrix sharding, and reliable detection of framework roots.

**Programs and layout.** Broke large monolithic `lib.rs` files into **instruction handler modules**; adopted **`InitSpace`** and explicit PDA bumps instead of magic account sizes; corrected several logic bugs (escrow, token swap invariant, counter authority checks, compression Bubblegum program id, and more). Expanded finance and token-extension coverage; reorganized transfer-hook examples (including block-list under Pinocchio).

**Documentation.** Rewrote the root README (framework badges, clearer example blurbs, ASM links), ran a style and **truth audit** on READMEs, and linked canonical [Solana terminology](https://solana.com/docs/references/terminology) on first mention. Added this changelog, `CONTRIBUTING.md` (aligned with LiteSVM testing), README templates, per-example Anchor and Quasar READMEs, fixed Husky for GUI git clients, removed unused maintainer scripts (`sync-package-json`, `cicd.sh`, local-validator helpers for the allow/block-list UI), dropped the orphan `tokens/spl-token-minter/` tree, and removed legacy root `package.json` dependencies (web3.js, Bankrun, chai).

**Removed / deferred.** Dropped duplicate or WIP trees (duplicate block-list Pinocchio copy, Quasar metadata example blocked on `sol_realloc`, root `yarn.lock`). Some examples remain excluded from CI via `.ghaignore` until they build cleanly again (compression, escrow, pyth, and others - see that file for the live list).

## Before June 2026

There was **no changelog** before June 2026. Older history lives in git only.