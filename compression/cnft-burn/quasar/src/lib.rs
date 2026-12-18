#![no_std]

use quasar_lang::{cpi::CpiAccount, prelude::*, wrapper::ProgramId};

mod proof;

/// Bubblegum Burn instruction discriminator.
const BURN_DISCRIMINATOR: [u8; 8] = [116, 110, 29, 56, 107, 219, 42, 93];

/// mpl-bubblegum program ID (BGUMAp9Gq7iTEuizy4pqaxsTyUCBK68MDfK752saRPUY).
const MPL_BUBBLEGUM_ID: Address = Address::new_from_array([
    0x98, 0x8b, 0x80, 0xeb, 0x79, 0x35, 0x28, 0x69, 0xb2, 0x24, 0x74, 0x5f, 0x59, 0xdd, 0xbf, 0x8a,
    0x26, 0x58, 0xca, 0x13, 0xdc, 0x68, 0x81, 0x21, 0x26, 0x35, 0x1c, 0xae, 0x07, 0xc1, 0xa5, 0xa5,
]);

/// SPL Account Compression program ID (cmtDvXumGCrqC1Age74AVPhSRVXJMd8PJS91L8KbNCK).
const SPL_ACCOUNT_COMPRESSION_ID: Address = Address::new_from_array([
    0x09, 0x2a, 0x13, 0xee, 0x95, 0xc4, 0x1c, 0xba, 0x08, 0xa6, 0x7f, 0x5a, 0xc6, 0x7e, 0x8d, 0xf7,
    0xe1, 0xda, 0x11, 0x62, 0x5e, 0x1d, 0x64, 0x13, 0x7f, 0x8f, 0x4f, 0x23, 0x83, 0x03, 0x7f, 0x14,
]);

/// The mpl-bubblegum program, for `Program<Bubblegum>`.
pub struct Bubblegum;

impl ProgramId for Bubblegum {
    const ID: Address = MPL_BUBBLEGUM_ID;
}

declare_id!("C6qxH8n6mZxrrbtMtYWYSp8JR8vkQ55X1o4EBg7twnMv");

/// The leaf to burn, in Bubblegum Burn's own argument order.
#[derive(InstructionData)]
pub struct BurnArgs {
    pub root: [u8; 32],
    pub data_hash: [u8; 32],
    pub creator_hash: [u8; 32],
    pub nonce: u64,
    pub index: u32,
}

#[program]
mod quasar_cnft_burn {
    use super::*;

    /// Burns a compressed NFT through Bubblegum. The leaf arrives as
    /// instruction data; the variable-length proof arrives as the remaining
    /// accounts.
    #[instruction(0)]
    pub fn burn_cnft(ctx: Ctx<BurnCnftAccountConstraints, BurnArgs>) -> Result<()> {
        handle_burn_cnft(ctx.accounts, &ctx.data)
    }
}

/// Accounts for burning a compressed NFT via mpl-bubblegum CPI.
#[derive(Accounts)]
pub struct BurnCnftAccountConstraints {
    #[account(mut)]
    pub leaf_owner: Signer,
    /// Tree authority PDA (seeds checked by Bubblegum).
    #[account(mut)]
    pub tree_authority: UncheckedAccount,
    /// Merkle tree account modified by the compression program.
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

fn handle_burn_cnft(accounts: BurnCnftAccountConstraints, args: &BurnArgs) -> Result<()> {
    let BurnCnftAccountConstraints {
        leaf_owner,
        tree_authority,
        mut merkle_tree,
        log_wrapper,
        compression_program,
        bubblegum_program,
        system_program,
        proof,
    } = accounts;

    // Build instruction data: discriminator + Bubblegum Burn wire layout
    // root(32) + data_hash(32) + creator_hash(32) + nonce(8) + index(4).
    // 8 + 32 + 32 + 32 + 8 + 4 = 116 bytes
    let mut ix_data = [0u8; 116];
    ix_data[0..8].copy_from_slice(&BURN_DISCRIMINATOR);
    ix_data[8..40].copy_from_slice(&args.root);
    ix_data[40..72].copy_from_slice(&args.data_hash);
    ix_data[72..104].copy_from_slice(&args.creator_hash);
    ix_data[104..112].copy_from_slice(&args.nonce.to_le_bytes());
    ix_data[112..116].copy_from_slice(&args.index.to_le_bytes());

    // Collect the proof nodes, at most `MAX_PROOF_NODES` of them.
    let mut nodes: [Option<UncheckedAccount>; proof::MAX_PROOF_NODES] =
        [const { None }; proof::MAX_PROOF_NODES];
    let mut count = 0;
    for (slot, node) in nodes.iter_mut().zip(proof) {
        *slot = Some(node?);
        count += 1;
    }

    // The layout of mpl-bubblegum Burn: tree_authority, leaf_owner (signer),
    // leaf_delegate (= leaf_owner, not signer), merkle_tree, log_wrapper,
    // compression_program, system_program, then the proof nodes.
    proof::invoke_with_proof(
        &bubblegum_program,
        [
            CpiAccount::readonly(&tree_authority),
            CpiAccount::readonly(&leaf_owner).signer(),
            CpiAccount::readonly(&leaf_owner),
            CpiAccount::writable(&mut merkle_tree),
            CpiAccount::readonly(&log_wrapper),
            CpiAccount::readonly(&compression_program),
            CpiAccount::readonly(&system_program),
        ],
        &nodes[..count],
        ix_data,
    )
}
