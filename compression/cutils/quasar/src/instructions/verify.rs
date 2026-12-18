use {
    crate::{
        AccountCompression, LeafArgs,
        bubblegum_types::{get_asset_id, leaf_schema_v1_hash},
        proof, *,
    },
    quasar_lang::cpi::CpiAccount,
};

/// spl-account-compression verify_leaf discriminator: sha256("global:verify_leaf")[..8]
const VERIFY_LEAF_DISCRIMINATOR: [u8; 8] = [0x7c, 0xdc, 0x16, 0xdf, 0x68, 0x0a, 0xfa, 0xe0];

/// Accounts for verifying a compressed NFT leaf in the merkle tree.
#[derive(Accounts)]
pub struct VerifyAccountConstraints {
    pub leaf_owner: Signer,
    /// Leaf delegate.
    pub leaf_delegate: UncheckedAccount,
    /// Merkle tree to verify against.
    pub merkle_tree: UncheckedAccount,
    /// SPL Account Compression program.
    #[account(address = SPL_ACCOUNT_COMPRESSION_ID)]
    pub compression_program: Program<AccountCompression>,
    /// The proof nodes, in order from the leaf up.
    pub proof: Remaining<UncheckedAccount>,
}

pub fn handle_verify(accounts: VerifyAccountConstraints, args: &LeafArgs) -> Result<()> {
    let VerifyAccountConstraints {
        leaf_owner,
        leaf_delegate,
        merkle_tree,
        compression_program,
        proof,
    } = accounts;

    // Compute asset ID and leaf hash
    let asset_id = get_asset_id(merkle_tree.address(), args.nonce)?;
    let leaf_hash = leaf_schema_v1_hash(
        &asset_id,
        leaf_owner.address(),
        leaf_delegate.address(),
        args.nonce,
        &args.data_hash,
        &args.creator_hash,
    );

    // Build verify_leaf instruction data: discriminator(8) + root(32) + leaf(32) + index(4) = 76
    let mut ix_data = [0u8; 76];
    ix_data[0..8].copy_from_slice(&VERIFY_LEAF_DISCRIMINATOR);
    ix_data[8..40].copy_from_slice(&args.root);
    ix_data[40..72].copy_from_slice(&leaf_hash);
    ix_data[72..76].copy_from_slice(&args.index.to_le_bytes());

    // Collect the proof nodes, at most `MAX_PROOF_NODES` of them.
    let mut nodes: [Option<UncheckedAccount>; proof::MAX_PROOF_NODES] =
        [const { None }; proof::MAX_PROOF_NODES];
    let mut count = 0;
    for (slot, node) in nodes.iter_mut().zip(proof) {
        *slot = Some(node?);
        count += 1;
    }

    // Instruction accounts: merkle_tree, then the proof nodes.
    proof::invoke_with_proof(
        &compression_program,
        [CpiAccount::readonly(&merkle_tree)],
        &nodes[..count],
        ix_data,
    )
}
