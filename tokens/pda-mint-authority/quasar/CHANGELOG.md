# Changelog

## 2026-12-18

### Changed

- Moved to Quasar 0.2.0 (`0.2.0-release` branch, rev `5d6adbb`), which builds SBPFv3 programs with Solana CLI 4.x and Rust 1.100. Both instructions, their discriminators (`0` and `1`), their accounts, the `["mint"]` seeds and the canonical bump are unchanged.
- Instruction arguments are read from instruction-data structs, `Decimals` (`decimals: u8`) and `Amount` (`amount: u64`). The bytes on the wire are the same.
- The mint is a `Pda<UncheckedAccount, MintPda>` in `create_mint` and a `Pda<InterfaceAccount<Mint>, MintPda>` in `mint_tokens`, checked with `seeds()`. It is created with `quasar_lang::system::create`, which still tops up an address that already holds lamports. `initialize_mint2` and `mint_to` are built by hand with `quasar_lang::cpi::Cpi`: quasar-spl 0.2.0 has no public `initialize_mint2`, and its `token::mint_to` cannot take the mint as its own authority.
- `mint_to` passes the mint PDA writable and signing in the mint position (through `CpiAccount::paying`), beside the read-only signing entry for the authority. The runtime merges the two, so the call behaves the same.
- Tests moved from `src/tests.rs` to `tests/pda_mint_authority.rs` on the 0.2.0 `quasar-test` harness (Mollusk). The test builders no longer derive the mint PDA and program accounts, so the tests pass every account. The `spl-token` dev-dependency is replaced by `spl-token-interface`, `solana-program-pack` and `solana-program-option`.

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
