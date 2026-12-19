# Changelog

## 2026-12-18

### Changed

- Moved to Quasar 0.2.0 (`0.2.0-release` branch, rev `5d6adbb`), which builds SBPFv3 programs with Solana CLI 4.x and Rust 1.100. Both instructions, their discriminators (`0` and `1`), the `["mint"]` seeds and the canonical bump are unchanged.
- Breaking: the mint authority is now a separate PDA, `["mint_authority"]`, instead of the mint itself. `create_mint` and `mint_tokens` take a new `mint_authority` account after `mint`, and new mints name that PDA as their mint authority. A mint created by the 0.1.0 program is its own authority and cannot be minted by this version. Quasar 0.2.0 has no safe way to pass one account as both the mint and the signer of `MintTo`; the README's "Why a separate mint authority" explains it and what Quasar would need.
- Instruction arguments are read from instruction-data structs, `Decimals` (`decimals: u8`) and `Amount` (`amount: u64`). The bytes on the wire are the same.
- The mint is a `Pda<UncheckedAccount, MintPda>` in `create_mint` and a `Pda<InterfaceAccount<Mint>, MintPda>` in `mint_tokens`, checked with `seeds()`. It is created with `quasar_lang::system::create`, which still tops up an address that already holds lamports. `initialize_mint2` is built by hand with `quasar_lang::cpi::Cpi`, because quasar-spl 0.2.0 has no public `initialize_mint2`. `mint_tokens` calls `token::mint_to`, signed by the authority PDA.
- Tests moved from `src/tests.rs` to `tests/pda_mint_authority.rs` on the 0.2.0 `quasar-test` harness (Mollusk). The test builders no longer derive the mint PDA and program accounts, so the tests pass every account. New tests check that `mint_tokens` refuses an account other than the authority PDA (`InvalidSeeds`) and that the authority PDA cannot mint a mint that names another authority (SPL Token `OwnerMismatch`). The `spl-token` dev-dependency is replaced by `spl-token-interface`, `solana-program-pack` and `solana-program-option`.

## [2026-12-22]

### Fixed

- Only the program's upgrade authority can call `create_mint`. Any wallet could call it, so the
  first caller after deployment chose the token's decimals for good. The instruction now takes
  the program's `ProgramData` account as its second account, after `payer`, and fails with the
  new `NotUpgradeAuthority` error (6000) unless `payer` is the upgrade authority. Any wallet can
  still mint.

## [2026-12-17]

### Fixed

- `create_mint` works when the mint address already holds lamports. It used the System Program's
  `CreateAccount` only, which refuses such an address, so anyone could block the mint by sending
  SOL to the mint address first. It now calls `init_account`, which tops the address up to the
  rent minimum, then calls `Allocate` and `Assign`.

## [2026-07-22]

### Changed

- Migrated to Quasar 0.1.0 (`0.1.0-release` branch, rev `be60fca`): Quasar.toml
  rewritten to the 0.1.0 schema, `idl-build` feature added, and tests rewritten
  from the direct QuasarSVM harness to `quasar-test` (`#[quasar_test]`
  fixtures, `crate::cpi` instruction builders, `Outcome` assertions). The
  `quasar-svm`, `spl-token-interface`, and `solana-program-pack`
  dev-dependencies are gone (`spl-token` decodes the created mint);
  compute-unit prints were dropped pending recalibration under 0.1.0.
- 0.1.0 API fixes in the program source: `Seed` is now imported from
  `quasar_lang::cpi` (no longer in the prelude), and `initialize_mint2` is
  invoked through quasar-spl's `TokenCpi` trait
  (`token_program.initialize_mint2(...)`).

## 2026-07-07

Added this changelog. Changes prior to this date were tracked in git history only.
