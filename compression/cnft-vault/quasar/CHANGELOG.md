# Changelog

## [2026-12-18]

### Fixed

- `initialize_vault` made the first wallet to call it the vault's authority, so
  anyone could call it before the deployer and control every cNFT later sent to
  the vault. It now takes the program's `ProgramData` account and must be
  signed by the program's upgrade authority; any other signer fails with
  `VaultError::NotUpgradeAuthority`. A new test has another wallet call first.

### Changed

- Migrated to Quasar 0.2.0 (`0.2.0-release` branch, rev `5d6adbb`), which builds SBPFv3 with
  Solana CLI 4.x and Rust 1.100. The three instructions, their discriminators (0, 1 and 2), the
  vault seeds (`["cNFT-vault"]`), the `Vault` layout and the error codes (6000 to 6002) are
  unchanged.
- The Transfer arguments are one `WithdrawArgs` struct, and `withdraw_two_cnfts`'s are one
  `WithdrawTwoArgs` struct, with the fields in the same order; the bytes on the wire are
  unchanged. The proofs are still the remaining accounts, now a `Remaining<UncheckedAccount>`
  field.
- Client change in `withdraw_two_cnfts`: Quasar 0.2.0 rejects an account that appears twice in an
  instruction, so `tree_authority2`, `new_leaf_owner2` and `merkle_tree2` are now optional. A
  client whose second cNFT shares the first one's tree or recipient passes the program's own
  address in that position (`None` in the generated client) instead of repeating the account.
  0.1.0 accepted the repeated account (`dup`); it now fails with `DuplicateAccount` (custom
  error 3000).
- A proof node whose address repeats another account of the instruction (for example
  `11111111111111111111111111111111`, the System Program, which is the node of an empty leaf, or
  a node both proofs of `withdraw_two_cnfts` share) also fails with `DuplicateAccount`, where
  0.1.0 accepted it.
- The Bubblegum calls go through Quasar 0.2.0's `Cpi`, which takes a fixed number of accounts, so
  `src/proof.rs` picks a call of the exact size for each proof length up to 24 nodes. This makes
  the program larger (about 110 KB). The `solana-instruction-view` and `solana-instruction`
  dependencies are gone, and so is the `unsafe` account access.
- Quasar 0.2.0 has no public logging function, so the program logs through `solana-msg`'s
  `sol_log` (a new dependency). The messages are unchanged.
- Tests moved to `tests/cnft_vault.rs` on the 0.2.0 `quasar-test` harness (Mollusk). Because of
  the duplicate-account rule, each test tree is now filled (8 cNFTs) and the tests withdraw its
  last cNFT, whose proof (read from the tree account) holds no empty nodes; the assertions are
  unchanged.

## [2026-07-22]

### Changed

- Migrated to Quasar 0.1.0 (`0.1.0-release` branch, rev `be60fca`): Quasar.toml
  rewritten to the 0.1.0 schema, `idl-build` feature added, and tests rewritten
  from the direct QuasarSVM harness to `quasar-test` (`#[quasar_test]`
  fixtures, `crate::cpi` instruction builders, `Outcome` assertions). The
  previously-floating `quasar-lang` git dependency is now pinned by rev; the
  `quasar-svm` git dev-dependency, the generated-client path dev-dependency,
  and the unused `solana-address` dev-dep are gone. The borsh/keccak
  Bubblegum-mirroring helpers (metadata hashing, merkle-tree account layout)
  are unchanged; only the harness layer moved.

## 2026-07-07

Added this changelog. Changes prior to this date were tracked in git history only.
