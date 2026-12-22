# Changelog

## 2026-12-18

### Changed

- Moved to Quasar 0.2.0 (`0.2.0-release` branch, rev `1515a67`), which builds SBPFv3 programs with Solana CLI 4.x and Rust 1.100. Both instructions, their discriminators (`0` and `1`) and their accounts are unchanged.
- Instruction arguments are read from instruction-data structs, `Decimals` (`decimals: u8`) and `Amount` (`amount: u64`). The bytes on the wire are the same.
- `initialize_mint2` is now built by hand with `quasar_lang::cpi::Cpi`: quasar-spl 0.2.0 has no public helper for it. The mint is created with `quasar_lang::system::create`, and `mint_tokens` calls `token::mint_to`.
- The mint and token account in `mint_tokens` are `InterfaceAccount<Mint>` and `InterfaceAccount<TokenAccount>`, with `Program<Token>` limiting the call to classic SPL Token.
- `quasar_lang::system::create` also succeeds when the new account's address already holds lamports: it tops the balance up to the rent minimum, then allocates and assigns the account. The 0.1.0 program's raw `CreateAccount` failed in that case.
- Tests moved from `src/tests.rs` to `tests/create_token.rs` on the 0.2.0 `quasar-test` harness (Mollusk). The `spl-token` dev-dependency is replaced by `spl-token-interface`, `solana-program-pack` and `solana-program-option`.

## [2026-07-22]

### Changed

- Migrated to Quasar 0.1.0 (`0.1.0-release` branch, rev `be60fca`): Quasar.toml
  rewritten to the 0.1.0 schema, `idl-build` feature added, and tests rewritten
  from the direct QuasarSVM harness to `quasar-test` (`#[quasar_test]`
  fixtures, `crate::cpi` instruction builders, `Outcome` assertions). The
  `quasar-svm` git dev-dependency is gone; compute-unit prints were dropped
  pending recalibration under 0.1.0.
- `initialize_mint2` is now invoked through quasar-spl's `TokenCpi` trait
  (`token_program.initialize_mint2(...)`); 0.1.0 removed the free-function
  re-export.

## 2026-07-07

Added this changelog. Changes prior to this date were tracked in git history only.
