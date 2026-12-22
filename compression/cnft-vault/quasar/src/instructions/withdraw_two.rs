use {
    super::withdraw::transfer_data,
    crate::{Bubblegum, WithdrawTwoArgs, error::VaultError, proof, state::Vault, *},
    quasar_lang::cpi::CpiAccount,
    solana_msg::sol_log,
};

/// Accounts for withdrawing two compressed NFTs from the vault in one transaction.
/// Each cNFT can be from a different merkle tree.
#[derive(Accounts)]
pub struct WithdrawTwoCnftsAccountConstraints {
    /// The stored vault authority. Only this signer may withdraw.
    pub authority: Signer,

    /// Vault PDA that owns the cNFTs (as Bubblegum leaf owner) and signs
    /// both transfers via invoke_signed.
    #[account(
        has_one(authority @ VaultError::InvalidWithdrawAuthority),
        seeds(bump = vault.bump()),
    )]
    pub vault: Pda<Account<Vault>>,

    /// Tree authority PDA for tree 1.
    #[account(mut)]
    pub tree_authority1: UncheckedAccount,
    /// Recipient for cNFT 1.
    pub new_leaf_owner1: UncheckedAccount,
    /// Merkle tree for cNFT 1.
    #[account(mut)]
    pub merkle_tree1: UncheckedAccount,
    // Both cNFTs can live in the same tree and go to the same recipient, but
    // Quasar 0.2.0 rejects an account that appears twice in an instruction.
    // So each of the second tree's accounts and its recipient is optional:
    // the client passes this program's address in its place to mean "the
    // same as for cNFT 1".
    /// Tree authority PDA for tree 2, or this program's address for
    /// `tree_authority1`.
    #[account(mut)]
    pub tree_authority2: Option<UncheckedAccount>,
    /// Recipient for cNFT 2, or this program's address for `new_leaf_owner1`.
    pub new_leaf_owner2: Option<UncheckedAccount>,
    /// Merkle tree for cNFT 2, or this program's address for `merkle_tree1`.
    #[account(mut)]
    pub merkle_tree2: Option<UncheckedAccount>,
    /// SPL Noop log wrapper.
    pub log_wrapper: UncheckedAccount,
    /// SPL Account Compression program.
    #[account(address = SPL_ACCOUNT_COMPRESSION_ID)]
    pub compression_program: UncheckedAccount,
    /// mpl-bubblegum program.
    #[account(address = MPL_BUBBLEGUM_ID)]
    pub bubblegum_program: Program<Bubblegum>,
    pub system_program: Program<SystemProgram>,
    /// Both proofs, cNFT 1's then cNFT 2's.
    pub proof: Remaining<UncheckedAccount>,
}

pub fn handle_withdraw_two_cnfts(
    accounts: WithdrawTwoCnftsAccountConstraints,
    args: &WithdrawTwoArgs,
) -> Result<()> {
    let WithdrawTwoCnftsAccountConstraints {
        vault,
        mut tree_authority1,
        new_leaf_owner1,
        mut merkle_tree1,
        mut tree_authority2,
        new_leaf_owner2,
        mut merkle_tree2,
        log_wrapper,
        compression_program,
        bubblegum_program,
        system_program,
        proof,
        ..
    } = accounts;
    let proof_1_length = args.proof_1_length as usize;
    let proof_2_length = args.proof_2_length as usize;

    // Collect all the proof nodes (proof1 ++ proof2).
    let mut nodes: [Option<UncheckedAccount>; proof::MAX_PROOF_NODES * 2] =
        [const { None }; proof::MAX_PROOF_NODES * 2];
    let mut total_proofs = 0usize;
    for (slot, node) in nodes.iter_mut().zip(proof) {
        *slot = Some(node?);
        total_proofs += 1;
    }

    // The proof lengths are client-supplied: bounds-check them against the
    // accounts actually provided before splitting, so adversarial input gets
    // a clean named error instead of misattributed proof nodes.
    require!(
        proof_1_length
            .checked_add(proof_2_length)
            .is_some_and(|total| total == total_proofs),
        VaultError::ProofLengthMismatch
    );
    let (proof1, rest) = nodes.split_at(proof_1_length);
    let proof2 = &rest[..proof_2_length];

    let signer = vault.signer();

    // --- Withdraw cNFT #1 ---
    sol_log("withdrawing cNFT#1");
    proof::invoke_signed_with_proof(
        &bubblegum_program,
        [
            CpiAccount::readonly(&tree_authority1),
            CpiAccount::readonly(&vault).signer(),
            CpiAccount::readonly(&vault),
            CpiAccount::readonly(&new_leaf_owner1),
            CpiAccount::writable(&mut merkle_tree1),
            CpiAccount::readonly(&log_wrapper),
            CpiAccount::readonly(&compression_program),
            CpiAccount::readonly(&system_program),
        ],
        proof1,
        transfer_data(
            &args.root1,
            &args.data_hash1,
            &args.creator_hash1,
            args.nonce1,
            args.index1,
        ),
        &signer,
    )?;

    // --- Withdraw cNFT #2 ---
    sol_log("withdrawing cNFT#2");
    let tree_authority2 = tree_authority2.as_mut().unwrap_or(&mut tree_authority1);
    let new_leaf_owner2 = new_leaf_owner2.as_ref().unwrap_or(&new_leaf_owner1);
    let merkle_tree2 = merkle_tree2.as_mut().unwrap_or(&mut merkle_tree1);
    proof::invoke_signed_with_proof(
        &bubblegum_program,
        [
            CpiAccount::readonly(tree_authority2),
            CpiAccount::readonly(&vault).signer(),
            CpiAccount::readonly(&vault),
            CpiAccount::readonly(new_leaf_owner2),
            CpiAccount::writable(merkle_tree2),
            CpiAccount::readonly(&log_wrapper),
            CpiAccount::readonly(&compression_program),
            CpiAccount::readonly(&system_program),
        ],
        proof2,
        transfer_data(
            &args.root2,
            &args.data_hash2,
            &args.creator_hash2,
            args.nonce2,
            args.index2,
        ),
        &signer,
    )?;

    sol_log("successfully sent cNFTs");
    Ok(())
}
