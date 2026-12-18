# cNFT Vault (Quasar)

Hold compressed NFTs in a PDA vault and let the stored vault authority withdraw them.

See also: the [repository catalog](../../../README.md).

## Authority model

Deposits are plain Bubblegum transfers to the **vault PDA** (seeds `["cNFT-vault"]`); no program instruction runs on deposit. Because of that, withdraw authorization is per-vault, not per-deposit: `initialize_vault` creates the vault PDA as a `Vault` state account and stores the signer as its **authority**. Only the program's upgrade authority (the wallet that deployed the program) can call `initialize_vault`, so nobody else can create the vault first and become its authority. The handler reads the upgrade authority from the program's `ProgramData` account and refuses any other signer with `VaultError::NotUpgradeAuthority`. A program whose upgrade authority has been removed can no longer create its vault. Both withdraw handlers require that stored authority as a `Signer` (`has_one(authority)`) and reject any other signer with `VaultError::InvalidWithdrawAuthority` before the Bubblegum CPI runs. The same PDA doubles as the Bubblegum leaf owner and signs the transfer CPIs via `invoke_signed`. The seeds, state layout, and error codes match the [Anchor](../anchor/) twin.

Three handlers:

- `initialize_vault` - creates the vault PDA and stores the withdraw authority. Only the program's upgrade authority can call it.
- `withdraw_cnft` - withdraws one cNFT to a recipient chosen by the authority.
- `withdraw_two_cnfts` - withdraws two cNFTs (possibly from different trees) in a single transaction. The client passes `proof_1_length` and `proof_2_length` to split the proof accounts between the two Bubblegum transfers; the handler rejects lengths that do not add up to the supplied proof accounts with `VaultError::ProofLengthMismatch`. Quasar 0.2 rejects an account that appears twice in an instruction, so when the second cNFT shares its tree or its recipient with the first, the client passes the program's own address in place of `tree_authority2`, `merkle_tree2` or `new_leaf_owner2` (the generated client's `None`) to mean "the same as for the first cNFT".

The vault is global to the program deployment: there is one vault PDA with one authority, so anyone who deposits a cNFT is entrusting it to that authority.

## Setup

From `compression/cnft-vault/quasar/`:

```bash
quasar build
```

Prerequisites: [Quasar](https://quasar-lang.com/docs) CLI and [Agave](https://docs.anza.xyz/) toolchain (see `Quasar.toml`).

## Testing

An integration suite on the `quasar-test` harness (Mollusk) lives in `tests/cnft_vault.rs`. It loads the same mainnet-dumped fixture binaries as the Anchor twin (Bubblegum, SPL Account Compression, SPL Noop, from `../anchor/tests/fixtures/`), creates Bubblegum trees, fills them with cNFTs owned by the vault PDA, and exercises the withdraw handlers end to end. The suite covers authority withdraws (single and two-cNFT), rejection of non-authority signers, stale-root replays, and out-of-range proof lengths.

```bash
quasar build
quasar test
```

## Usage

Read `src/` and `Quasar.toml`. Compare with the [Anchor](../anchor/) variant in the same example.
