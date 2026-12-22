use {
    crate::{Bubblegum, WithdrawArgs, error::VaultError, proof, state::Vault, *},
    quasar_lang::cpi::CpiAccount,
};

/// Transfer args byte length: root(32) + data_hash(32) + creator_hash(32) + nonce(8) + index(4).
const TRANSFER_ARGS_LEN: usize = 108;

/// Builds mpl-bubblegum Transfer instruction data: the discriminator, then
/// the arguments in Bubblegum's wire layout.
pub(crate) fn transfer_data(
    root: &[u8; 32],
    data_hash: &[u8; 32],
    creator_hash: &[u8; 32],
    nonce: u64,
    index: u32,
) -> [u8; 8 + TRANSFER_ARGS_LEN] {
    let mut ix_data = [0u8; 8 + TRANSFER_ARGS_LEN];
    ix_data[0..8].copy_from_slice(&TRANSFER_DISCRIMINATOR);
    ix_data[8..40].copy_from_slice(root);
    ix_data[40..72].copy_from_slice(data_hash);
    ix_data[72..104].copy_from_slice(creator_hash);
    ix_data[104..112].copy_from_slice(&nonce.to_le_bytes());
    ix_data[112..116].copy_from_slice(&index.to_le_bytes());
    ix_data
}

/// Accounts for withdrawing a single compressed NFT from the vault.
#[derive(Accounts)]
pub struct WithdrawCnftAccountConstraints {
    /// The stored vault authority. Only this signer may withdraw.
    pub authority: Signer,

    /// Vault PDA that owns the cNFT (as Bubblegum leaf owner) and signs the
    /// transfer via invoke_signed.
    #[account(
        has_one(authority @ VaultError::InvalidWithdrawAuthority),
        seeds(bump = vault.bump()),
    )]
    pub vault: Pda<Account<Vault>>,

    /// Tree authority PDA (seeds checked by Bubblegum).
    #[account(mut)]
    pub tree_authority: UncheckedAccount,
    /// New owner to receive the cNFT.
    pub new_leaf_owner: UncheckedAccount,
    /// Merkle tree account.
    #[account(mut)]
    pub merkle_tree: UncheckedAccount,
    /// SPL Noop log wrapper.
    pub log_wrapper: UncheckedAccount,
    /// SPL Account Compression program.
    #[account(address = SPL_ACCOUNT_COMPRESSION_ID)]
    pub compression_program: UncheckedAccount,
    /// mpl-bubblegum program.
    #[account(address = MPL_BUBBLEGUM_ID)]
    pub bubblegum_program: Program<Bubblegum>,
    pub system_program: Program<SystemProgram>,
    /// The proof nodes, in order from the leaf up.
    pub proof: Remaining<UncheckedAccount>,
}

pub fn handle_withdraw_cnft(
    accounts: WithdrawCnftAccountConstraints,
    args: &WithdrawArgs,
) -> Result<()> {
    let WithdrawCnftAccountConstraints {
        vault,
        tree_authority,
        new_leaf_owner,
        mut merkle_tree,
        log_wrapper,
        compression_program,
        bubblegum_program,
        system_program,
        proof,
        ..
    } = accounts;

    let ix_data = transfer_data(
        &args.root,
        &args.data_hash,
        &args.creator_hash,
        args.nonce,
        args.index,
    );

    // Collect the proof nodes, at most `MAX_PROOF_NODES` of them.
    let mut nodes: [Option<UncheckedAccount>; proof::MAX_PROOF_NODES] =
        [const { None }; proof::MAX_PROOF_NODES];
    let mut count = 0;
    for (slot, node) in nodes.iter_mut().zip(proof) {
        *slot = Some(node?);
        count += 1;
    }

    // The mpl-bubblegum Transfer layout: tree_config, leaf_owner (the vault,
    // signing), leaf_delegate (also the vault), new_leaf_owner, merkle_tree,
    // log_wrapper, compression_program, system_program, then the proof.
    let signer = vault.signer();
    proof::invoke_signed_with_proof(
        &bubblegum_program,
        [
            CpiAccount::readonly(&tree_authority),
            CpiAccount::readonly(&vault).signer(),
            CpiAccount::readonly(&vault),
            CpiAccount::readonly(&new_leaf_owner),
            CpiAccount::writable(&mut merkle_tree),
            CpiAccount::readonly(&log_wrapper),
            CpiAccount::readonly(&compression_program),
            CpiAccount::readonly(&system_program),
        ],
        &nodes[..count],
        ix_data,
        &signer,
    )
}
