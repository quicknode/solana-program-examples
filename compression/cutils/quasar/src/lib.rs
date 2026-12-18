#![no_std]

use quasar_lang::{prelude::*, wrapper::ProgramId, zeropod::ArrayString};

mod bubblegum_types;
pub mod instructions;
mod proof;
pub use instructions::{MintAccountConstraints, VerifyAccountConstraints};

/// SPL Account Compression program ID (cmtDvXumGCrqC1Age74AVPhSRVXJMd8PJS91L8KbNCK).
const SPL_ACCOUNT_COMPRESSION_ID: Address = Address::new_from_array([
    0x09, 0x2a, 0x13, 0xee, 0x95, 0xc4, 0x1c, 0xba, 0x08, 0xa6, 0x7f, 0x5a, 0xc6, 0x7e, 0x8d, 0xf7,
    0xe1, 0xda, 0x11, 0x62, 0x5e, 0x1d, 0x64, 0x13, 0x7f, 0x8f, 0x4f, 0x23, 0x83, 0x03, 0x7f, 0x14,
]);

/// mpl-bubblegum program ID (BGUMAp9Gq7iTEuizy4pqaxsTyUCBK68MDfK752saRPUY).
const MPL_BUBBLEGUM_ID: Address = Address::new_from_array([
    0x98, 0x8b, 0x80, 0xeb, 0x79, 0x35, 0x28, 0x69, 0xb2, 0x24, 0x74, 0x5f, 0x59, 0xdd, 0xbf, 0x8a,
    0x26, 0x58, 0xca, 0x13, 0xdc, 0x68, 0x81, 0x21, 0x26, 0x35, 0x1c, 0xae, 0x07, 0xc1, 0xa5, 0xa5,
]);

/// The mpl-bubblegum program, for `Program<Bubblegum>`.
pub struct Bubblegum;

impl ProgramId for Bubblegum {
    const ID: Address = MPL_BUBBLEGUM_ID;
}

/// The SPL Account Compression program, for `Program<AccountCompression>`.
pub struct AccountCompression;

impl ProgramId for AccountCompression {
    const ID: Address = SPL_ACCOUNT_COMPRESSION_ID;
}

declare_id!("BuFyrgRYzg2nPhqYrxZ7d9uYUs4VXtxH71U8EcoAfTQZ");

/// The new cNFT's metadata URI, at most 256 bytes. Instruction data has one
/// size in Quasar 0.2, so it is a `u32` length followed by all 256 bytes of
/// room.
#[derive(InstructionData)]
pub struct MintArgs {
    pub uri: ArrayString<256>,
}

/// The leaf to verify, in Bubblegum's own argument order.
#[derive(InstructionData)]
pub struct LeafArgs {
    pub root: [u8; 32],
    pub data_hash: [u8; 32],
    pub creator_hash: [u8; 32],
    pub nonce: u64,
    pub index: u32,
}

#[program]
mod quasar_cutils {
    use super::*;

    /// Mint a compressed NFT to a collection via MintToCollectionV1.
    #[instruction(0)]
    pub fn mint(mut ctx: Ctx<MintAccountConstraints, MintArgs>) -> Result<()> {
        let MintArgs { uri } = ctx.data;
        instructions::handle_mint(&mut ctx.accounts, &uri)
    }

    /// Verify a compressed NFT leaf exists in the merkle tree. The leaf
    /// arrives as instruction data; the proof stays dynamic, as the
    /// remaining accounts.
    #[instruction(1)]
    pub fn verify(ctx: Ctx<VerifyAccountConstraints, LeafArgs>) -> Result<()> {
        instructions::handle_verify(ctx.accounts, &ctx.data)
    }
}
