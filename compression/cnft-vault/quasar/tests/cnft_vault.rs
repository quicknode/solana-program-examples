//! Integration tests for the cnft-vault Quasar program, on the `quasar-test`
//! harness (Mollusk).
//!
//! Ported from the Anchor twin's LiteSVM suite. The test world loads the
//! program plus the three mainnet fixtures (mpl-bubblegum,
//! spl-account-compression, spl-noop) from `../anchor/tests/fixtures/`, then:
//!   1. Initializes the vault PDA via `initialize_vault`, storing the
//!      withdraw authority.
//!   2. Creates a Bubblegum Merkle tree (max_depth=3, max_buffer_size=8,
//!      canopy=0) via `create_tree_config`. The pre-allocated tree account is
//!      installed as a compression-program-owned account, standing in for the
//!      system `create_account` step.
//!   3. Mints cNFTs whose leaf owner is the vault PDA via `mint_v1`, until the
//!      tree is full.
//!   4. Recomputes `data_hash` / `creator_hash` exactly as Bubblegum does and
//!      reads the proof for the last leaf from the tree account.
//!   5. Calls the program's withdraw handlers, which CPI Bubblegum `Transfer`
//!      signed by the vault PDA.
//!
//! The tree is filled because Quasar 0.2.0 rejects an account that appears
//! twice in an instruction. The proof of a leaf in an otherwise-empty tree is
//! made of empty nodes: the first is `[0; 32]`, the System Program's address,
//! which the instruction already names, and two such trees have the same
//! proof. In a full tree every proof node is a hash of that tree's leaves.
//!
//! Coverage:
//!   - withdraw by the stored authority succeeds (single and two-cNFT)
//!   - withdraw by a non-authority signer fails with
//!     `VaultError::InvalidWithdrawAuthority`
//!   - replaying a withdraw with the now-stale root fails
//!   - a two-cNFT withdraw whose proof lengths do not match the supplied
//!     proof accounts fails with `VaultError::ProofLengthMismatch`

use {
    borsh::BorshSerialize,
    quasar_cnft_vault::{ID, WithdrawArgs, WithdrawTwoArgs, error::VaultError, state::Vault},
    quasar_lang::{
        Address,
        client::{AccountMeta, Instruction},
        pda::Seeds,
    },
    quasar_test::{Outcome, Test},
    solana_keccak_hasher::hashv,
};

// ---- Program IDs ----------------------------------------------------------

const SYSTEM: Address = Address::new_from_array([0; 32]);
const BUBBLEGUM_ID: Address =
    Address::from_str_const("BGUMAp9Gq7iTEuizy4pqaxsTyUCBK68MDfK752saRPUY");
const COMPRESSION_ID: Address =
    Address::from_str_const("cmtDvXumGCrqC1Age74AVPhSRVXJMd8PJS91L8KbNCK");
const NOOP_ID: Address = Address::from_str_const("noopb9bkMVfRPU8AsbpTUg8AQkHtKwMYZiFUjNRtMmV");

// ---- Bubblegum instruction discriminators ---------------------------------

const CREATE_TREE_CONFIG_DISC: [u8; 8] = [165, 83, 136, 142, 89, 202, 47, 220];
const MINT_V1_DISC: [u8; 8] = [145, 98, 192, 118, 184, 147, 118, 104];

// ---- Tree parameters ------------------------------------------------------

const MAX_DEPTH: u32 = 3;
const MAX_BUFFER_SIZE: u32 = 8;
/// A tree of depth 3 holds 8 leaves; the tests withdraw the last.
const LEAVES: u64 = 1 << MAX_DEPTH;
const LAST_LEAF: u64 = LEAVES - 1;

/// Lamports for the prefabricated tree accounts; comfortably above rent
/// exemption for every account size used here.
const FUNDING_LAMPORTS: u64 = 1_000_000_000;

// Deterministic addresses keep tests independent of discovery order.
const PAYER: Address = Address::new_from_array([1; 32]);
const AUTHORITY: Address = Address::new_from_array([2; 32]);
const RECIPIENT: Address = Address::new_from_array([3; 32]);
const ATTACKER: Address = Address::new_from_array([4; 32]);
const MERKLE_TREE_1: Address = Address::new_from_array([5; 32]);
const MERKLE_TREE_2: Address = Address::new_from_array([6; 32]);

// ---- MetadataArgs (mirrors mpl_bubblegum::types::MetadataArgs borsh layout) ----

#[derive(BorshSerialize, Clone)]
struct Creator {
    address: [u8; 32],
    verified: bool,
    share: u8,
}

#[derive(BorshSerialize, Clone)]
enum TokenProgramVersion {
    #[allow(dead_code)]
    Original,
    #[allow(dead_code)]
    Token2022,
}

#[derive(BorshSerialize, Clone)]
struct MetadataArgs {
    name: String,
    symbol: String,
    uri: String,
    seller_fee_basis_points: u16,
    primary_sale_happened: bool,
    is_mutable: bool,
    edition_nonce: Option<u8>,
    token_standard: Option<u8>, // TokenStandard enum, encoded by variant index
    collection: Option<u8>,     // None - Collection, kept absent
    uses: Option<u8>,           // None - Uses, kept absent
    token_program_version: TokenProgramVersion,
    creators: Vec<Creator>,
}

// ---- Hashing, exactly as the Bubblegum program does ------------------------

fn hash_metadata(metadata: &MetadataArgs) -> [u8; 32] {
    let serialized = borsh::to_vec(metadata).unwrap();
    let inner = hashv(&[serialized.as_slice()]).to_bytes();
    hashv(&[&inner, &metadata.seller_fee_basis_points.to_le_bytes()]).to_bytes()
}

fn hash_creators(creators: &[Creator]) -> [u8; 32] {
    let creator_data: Vec<Vec<u8>> = creators
        .iter()
        .map(|c| [c.address.as_ref(), &[c.verified as u8], &[c.share]].concat())
        .collect();
    hashv(
        creator_data
            .iter()
            .map(|c| c.as_slice())
            .collect::<Vec<&[u8]>>()
            .as_slice(),
    )
    .to_bytes()
}

// ---- ConcurrentMerkleTree<3,8> account layout ------------------------------
//
// account_data = header (56 bytes) || zero-copy ConcurrentMerkleTree (1248) || canopy (0)
//
// Header (ConcurrentMerkleTreeHeader): account_type(1) + header-enum-discriminant(1)
//   + V1{ max_buffer_size(4), max_depth(4), authority(32), creation_slot(8),
//         is_batch_initialized(1), _padding[5] } = 56 bytes total.
//
// ConcurrentMerkleTree<3,8> (#[repr(C)]):
//   sequence_number u64 (off 0)
//   active_index    u64 (off 8)
//   buffer_size     u64 (off 16)
//   change_logs [ChangeLog<3>; 8]  (off 24), stride = 136
//       ChangeLog<3> = root[32] + path[3*32] + index u32 + _padding u32 = 136
//   rightmost_proof Path<3> (off 24 + 8 * 136)
//       Path<3> = proof[3*32] + leaf[32] + index u32 + _padding u32 = 136
//
// Current root = change_logs[active_index].root. The rightmost proof is the
// proof of the last leaf appended.

const HEADER_SIZE: usize = 56;
const CHANGELOG_STRIDE: usize = 32 + 3 * 32 + 4 + 4; // 136
const RIGHTMOST_PROOF_OFFSET: usize = 24 + CHANGELOG_STRIDE * MAX_BUFFER_SIZE as usize;
const CMT_SIZE: usize = {
    let path = 3 * 32 + 32 + 4 + 4; // 136
    RIGHTMOST_PROOF_OFFSET + path
};
const TREE_ACCOUNT_SIZE: usize = HEADER_SIZE + CMT_SIZE;

fn read_current_root(data: &[u8]) -> [u8; 32] {
    let tree = &data[HEADER_SIZE..];
    let active_index = u64::from_le_bytes(tree[8..16].try_into().unwrap()) as usize;
    let root_off = 24 + active_index * CHANGELOG_STRIDE;
    tree[root_off..root_off + 32].try_into().unwrap()
}

fn read_rightmost_proof(data: &[u8]) -> [[u8; 32]; MAX_DEPTH as usize] {
    let proof = &data[HEADER_SIZE + RIGHTMOST_PROOF_OFFSET..];
    core::array::from_fn(|level| proof[level * 32..level * 32 + 32].try_into().unwrap())
}

// ---- Fixture setup ----------------------------------------------------------

/// One full Bubblegum tree whose cNFTs are owned by the vault PDA, plus
/// everything needed to withdraw its last cNFT (root, hashes, proof).
struct TreeWithVaultCnft {
    merkle_tree: Address,
    tree_config: Address,
    root: [u8; 32],
    data_hash: [u8; 32],
    creator_hash: [u8; 32],
    proof: [[u8; 32]; MAX_DEPTH as usize],
}

/// The loader that owns every upgradeable program and its `ProgramData`
/// account.
const UPGRADEABLE_LOADER_ID: Address =
    Address::from_str_const("BPFLoaderUpgradeab1e11111111111111111111111");

fn fixture(name: &str) -> Vec<u8> {
    let path = format!(
        "{}/../anchor/tests/fixtures/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read(&path).unwrap_or_else(|error| panic!("{path}: {error}"))
}

fn vault_address() -> (Address, u8) {
    Vault::seeds().canonical(&ID).unwrap()
}

/// The `ProgramData` account the loader keeps for this program.
fn program_data_address() -> Address {
    Seeds::new([ID.as_ref()])
        .canonical(&UPGRADEABLE_LOADER_ID)
        .unwrap()
        .0
}

/// Install this program's `ProgramData` account naming `upgrade_authority`,
/// as a real deploy by that wallet would. The layout is a 4-byte tag, an
/// 8-byte slot, a 1-byte "has authority" flag, then the authority's address.
fn add_program_data(test: &mut Test, upgrade_authority: Address) {
    let mut data = vec![3, 0, 0, 0];
    data.extend_from_slice(&0u64.to_le_bytes());
    data.push(1);
    data.extend_from_slice(upgrade_authority.as_ref());
    test.set(
        program_data_address(),
        UPGRADEABLE_LOADER_ID,
        FUNDING_LAMPORTS,
        data,
    );
}

fn initialize_vault(test: &mut Test, authority: Address) -> Outcome {
    let accounts = (authority, vault_address().0, program_data_address(), SYSTEM);
    test.run(quasar_cnft_vault::initialize_vault::instruction(
        accounts,
        (),
    ))
}

/// The program, with `AUTHORITY` as the wallet that deployed it and `ATTACKER`
/// funded, and the vault PDA's address as an empty system account.
fn world() -> Test {
    let mut test = Test::new(ID, "quasar_cnft_vault");
    test.set(AUTHORITY, SYSTEM, FUNDING_LAMPORTS, vec![]);
    test.set(ATTACKER, SYSTEM, FUNDING_LAMPORTS, vec![]);
    // `AUTHORITY` is also the wallet that deployed the program.
    add_program_data(&mut test, AUTHORITY);
    test.set(vault_address().0, SYSTEM, 0, vec![]);
    test
}

/// Load the external program fixtures (shared with the Anchor twin's LiteSVM
/// suite), fund the actors, and initialize the vault PDA with `AUTHORITY` as
/// its stored withdraw authority. Returns the vault PDA.
fn setup_vault() -> (Test, Address) {
    let mut test = world();
    test.add_elf(BUBBLEGUM_ID, &fixture("mpl_bubblegum.so"));
    test.add_elf(COMPRESSION_ID, &fixture("spl_account_compression.so"));
    test.add_elf(NOOP_ID, &fixture("spl_noop.so"));
    test.set(PAYER, SYSTEM, 100 * FUNDING_LAMPORTS, vec![]);
    test.set(RECIPIENT, SYSTEM, 0, vec![]);

    initialize_vault(&mut test, AUTHORITY).succeeds();

    (test, vault_address().0)
}

/// Create a Bubblegum tree at `merkle_tree` and fill it with cNFTs owned by
/// the vault.
fn create_tree_with_vault_cnft(
    test: &mut Test,
    vault: Address,
    merkle_tree: Address,
) -> TreeWithVaultCnft {
    // The allocated-but-uninitialized tree account the system program would
    // have created in the `create_account` step (a foreign-program account,
    // so prefabricating it is fine).
    test.set(
        merkle_tree,
        COMPRESSION_ID,
        FUNDING_LAMPORTS,
        vec![0; TREE_ACCOUNT_SIZE],
    );

    // tree_authority (a.k.a tree_config) PDA = [merkle_tree] under bubblegum.
    let (tree_config, _) = Seeds::new([merkle_tree.as_ref()])
        .canonical(&BUBBLEGUM_ID)
        .unwrap();
    test.set(tree_config, SYSTEM, 0, vec![]);

    // create_tree_config(max_depth, max_buffer_size, public=None)
    let create_tree_instruction = Instruction {
        program_id: BUBBLEGUM_ID,
        accounts: vec![
            AccountMeta::new(tree_config, false),
            AccountMeta::new(merkle_tree, false),
            AccountMeta::new(PAYER, true),
            AccountMeta::new_readonly(PAYER, true), // tree_creator
            AccountMeta::new_readonly(NOOP_ID, false),
            AccountMeta::new_readonly(COMPRESSION_ID, false),
            AccountMeta::new_readonly(SYSTEM, false),
        ],
        data: {
            let mut d = CREATE_TREE_CONFIG_DISC.to_vec();
            d.extend_from_slice(&MAX_DEPTH.to_le_bytes());
            d.extend_from_slice(&MAX_BUFFER_SIZE.to_le_bytes());
            d.push(0); // Option<bool>::None
            d
        },
    };
    test.run(create_tree_instruction).succeeds();

    // Build the MetadataArgs for the cNFTs we mint. The leaf owner /
    // delegate are the vault PDA, so the vault holds the cNFTs.
    let creator = Creator {
        address: PAYER.to_bytes(),
        verified: false,
        share: 100,
    };
    let metadata = MetadataArgs {
        name: "Vault cNFT".to_string(),
        symbol: "VCNFT".to_string(),
        uri: "https://example.com/nft.json".to_string(),
        seller_fee_basis_points: 500,
        primary_sale_happened: false,
        is_mutable: true,
        edition_nonce: None,
        token_standard: Some(0), // TokenStandard::NonFungible
        collection: None,
        uses: None,
        token_program_version: TokenProgramVersion::Original,
        creators: vec![creator],
    };

    // mint_v1 - leaf_owner and leaf_delegate are the vault PDA.
    let mint_instruction = Instruction {
        program_id: BUBBLEGUM_ID,
        accounts: vec![
            AccountMeta::new(tree_config, false),
            AccountMeta::new_readonly(vault, false),
            AccountMeta::new_readonly(vault, false), // leaf_delegate
            AccountMeta::new(merkle_tree, false),
            AccountMeta::new_readonly(PAYER, true),
            AccountMeta::new_readonly(PAYER, true), // tree_creator_or_delegate
            AccountMeta::new_readonly(NOOP_ID, false),
            AccountMeta::new_readonly(COMPRESSION_ID, false),
            AccountMeta::new_readonly(SYSTEM, false),
        ],
        data: {
            let mut d = MINT_V1_DISC.to_vec();
            d.extend_from_slice(&borsh::to_vec(&metadata).unwrap());
            d
        },
    };
    for _ in 0..LEAVES {
        test.run(mint_instruction.clone()).succeeds();
    }

    // Recompute data_hash and creator_hash exactly as Bubblegum does.
    let data_hash = hash_metadata(&metadata);
    let creator_hash = hash_creators(&metadata.creators);

    // Read the current root and the last leaf's proof from the onchain tree
    // account.
    let tree_data = test.data(&merkle_tree);
    let root = read_current_root(tree_data);
    let proof = read_rightmost_proof(tree_data);

    TreeWithVaultCnft {
        merkle_tree,
        tree_config,
        root,
        data_hash,
        creator_hash,
        proof,
    }
}

// ---- Instruction builders for the program under test ------------------------

/// Proof-node addresses enter the transaction as readonly metas; the harness
/// adds the missing accounts as empty system accounts.
fn proof_addresses(test: &mut Test, nodes: &[[u8; 32]]) -> Vec<Address> {
    nodes
        .iter()
        .map(|node| {
            let address = Address::new_from_array(*node);
            test.set(address, SYSTEM, 0, vec![]);
            address
        })
        .collect()
}

fn build_withdraw_cnft_instruction(
    test: &mut Test,
    signer: Address,
    tree: &TreeWithVaultCnft,
    recipient: Address,
) -> Instruction {
    // The last leaf of the full tree has nonce and index `LAST_LEAF`.
    let accounts = (
        signer,
        vault_address().0,
        tree.tree_config,
        recipient,
        tree.merkle_tree,
        NOOP_ID,
        COMPRESSION_ID,
        BUBBLEGUM_ID,
        SYSTEM,
        proof_addresses(test, &tree.proof),
    );
    quasar_cnft_vault::withdraw_cnft::instruction(
        accounts,
        WithdrawArgs {
            root: tree.root,
            data_hash: tree.data_hash,
            creator_hash: tree.creator_hash,
            nonce: LAST_LEAF,
            index: LAST_LEAF as u32,
        },
    )
}

fn build_withdraw_two_cnfts_instruction(
    test: &mut Test,
    signer: Address,
    tree1: &TreeWithVaultCnft,
    tree2: &TreeWithVaultCnft,
    recipient: Address,
    proof_1_length: u8,
    proof_2_length: u8,
) -> Instruction {
    let mut proof = proof_addresses(test, &tree1.proof);
    proof.extend(proof_addresses(test, &tree2.proof));
    // Both cNFTs go to `recipient`. An account cannot appear twice, so the
    // second recipient is left out (`None`, sent as this program's address),
    // which means "the same as the first".
    let accounts = (
        signer,
        vault_address().0,
        tree1.tree_config,
        recipient,
        tree1.merkle_tree,
        Some(tree2.tree_config),
        None,
        Some(tree2.merkle_tree),
        NOOP_ID,
        COMPRESSION_ID,
        BUBBLEGUM_ID,
        SYSTEM,
        proof,
    );
    quasar_cnft_vault::withdraw_two_cnfts::instruction(
        accounts,
        WithdrawTwoArgs {
            root1: tree1.root,
            data_hash1: tree1.data_hash,
            creator_hash1: tree1.creator_hash,
            nonce1: LAST_LEAF,
            index1: LAST_LEAF as u32,
            proof_1_length,
            root2: tree2.root,
            data_hash2: tree2.data_hash,
            creator_hash2: tree2.creator_hash,
            nonce2: LAST_LEAF,
            index2: LAST_LEAF as u32,
            proof_2_length,
        },
    )
}

// ---- Tests ------------------------------------------------------------------

#[test]
fn initialize_vault_stores_authority() {
    let (test, vault) = setup_vault();

    let (_, expected_bump) = vault_address();
    let state = test.read::<Vault>(&vault);
    assert_eq!(state.authority, AUTHORITY);
    assert_eq!(state.bump, expected_bump);
}

/// Maria (`AUTHORITY`) deployed the program, so she is its upgrade authority.
/// Before she has created the vault, Mallory (`ATTACKER`) calls
/// `initialize_vault`. The vault's authority can withdraw every cNFT the
/// vault holds, and the vault can only be created once, so if the first
/// caller became the authority Mallory would control the vault for good. Only
/// the upgrade authority may create it.
#[test]
fn initialize_vault_refuses_a_caller_that_is_not_the_upgrade_authority() {
    let mut test = world();
    let vault = vault_address().0;

    initialize_vault(&mut test, ATTACKER).fails(VaultError::NotUpgradeAuthority);
    assert!(
        test.owner(&vault) == SYSTEM && test.data(&vault).is_empty(),
        "Mallory created the vault"
    );

    // Maria creates the vault and is recorded as its authority.
    initialize_vault(&mut test, AUTHORITY).succeeds();
    assert_eq!(test.read::<Vault>(&vault).authority, AUTHORITY);
}

#[test]
fn withdraw_cnft_by_authority_succeeds_and_replay_fails() {
    let (mut test, vault) = setup_vault();
    let tree = create_tree_with_vault_cnft(&mut test, vault, MERKLE_TREE_1);

    let instruction = build_withdraw_cnft_instruction(&mut test, AUTHORITY, &tree, RECIPIENT);

    // The stored authority signs, so the withdraw succeeds (the vault PDA
    // signs the Bubblegum CPI via invoke_signed inside the program).
    test.run(instruction.clone()).succeeds();

    // After transfer, the leaf's owner changed (vault -> recipient), so the
    // root moved. A second withdraw replaying the same (root, hashes) must
    // fail: the cached root is stale and the leaf no longer hashes to it for
    // the vault.
    assert!(
        !test.run(instruction).is_ok(),
        "second withdraw must fail: leaf already transferred out of the vault"
    );
}

#[test]
fn withdraw_cnft_rejected_for_non_authority() {
    let (mut test, vault) = setup_vault();
    let tree = create_tree_with_vault_cnft(&mut test, vault, MERKLE_TREE_1);

    // An attacker signs their own withdraw attempt; the vault's stored
    // authority did not sign.
    let instruction = build_withdraw_cnft_instruction(&mut test, ATTACKER, &tree, RECIPIENT);

    test.run(instruction)
        .fails(VaultError::InvalidWithdrawAuthority);
}

#[test]
fn withdraw_two_cnfts_by_authority_succeeds_and_replay_fails() {
    let (mut test, vault) = setup_vault();
    let tree1 = create_tree_with_vault_cnft(&mut test, vault, MERKLE_TREE_1);
    let tree2 = create_tree_with_vault_cnft(&mut test, vault, MERKLE_TREE_2);

    let instruction = build_withdraw_two_cnfts_instruction(
        &mut test,
        AUTHORITY,
        &tree1,
        &tree2,
        RECIPIENT,
        MAX_DEPTH as u8,
        MAX_DEPTH as u8,
    );

    test.run(instruction).succeeds();

    // Both trees' roots moved, so both cNFTs left the vault: replaying the
    // single-tree withdraw against tree1 with the cached root fails.
    let replay_instruction =
        build_withdraw_cnft_instruction(&mut test, AUTHORITY, &tree1, RECIPIENT);
    assert!(
        !test.run(replay_instruction).is_ok(),
        "cNFT#1 already left the vault, replay must fail"
    );
}

#[test]
fn withdraw_two_cnfts_rejects_out_of_range_proof_length() {
    let (mut test, vault) = setup_vault();
    let tree1 = create_tree_with_vault_cnft(&mut test, vault, MERKLE_TREE_1);
    let tree2 = create_tree_with_vault_cnft(&mut test, vault, MERKLE_TREE_2);

    // Claim one more proof node for tree1 than the instruction supplies in
    // total: the bounds check must return ProofLengthMismatch instead of
    // splitting past the end of the supplied proof accounts.
    let supplied_proof_nodes = 2 * MAX_DEPTH as u8;
    let out_of_range_proof_1_length = supplied_proof_nodes + 1;

    let instruction = build_withdraw_two_cnfts_instruction(
        &mut test,
        AUTHORITY,
        &tree1,
        &tree2,
        RECIPIENT,
        out_of_range_proof_1_length,
        0,
    );

    test.run(instruction).fails(VaultError::ProofLengthMismatch);
}

#[test]
fn withdraw_two_cnfts_rejects_inconsistent_proof_lengths() {
    let (mut test, vault) = setup_vault();
    let tree1 = create_tree_with_vault_cnft(&mut test, vault, MERKLE_TREE_1);
    let tree2 = create_tree_with_vault_cnft(&mut test, vault, MERKLE_TREE_2);

    // proof_1_length is in range but the two lengths do not add up to the
    // supplied proof accounts, so the split would misattribute proof nodes.
    let instruction = build_withdraw_two_cnfts_instruction(
        &mut test,
        AUTHORITY,
        &tree1,
        &tree2,
        RECIPIENT,
        MAX_DEPTH as u8 - 1,
        MAX_DEPTH as u8,
    );

    test.run(instruction).fails(VaultError::ProofLengthMismatch);
}
