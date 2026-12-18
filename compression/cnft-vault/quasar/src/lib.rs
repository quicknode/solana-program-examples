#![no_std]

use quasar_lang::{prelude::*, wrapper::ProgramId};

pub mod error;
pub mod instructions;
mod proof;
pub mod state;
pub use instructions::{
    InitializeVaultAccountConstraints, WithdrawCnftAccountConstraints,
    WithdrawTwoCnftsAccountConstraints,
};

/// mpl-bubblegum Transfer instruction discriminator.
const TRANSFER_DISCRIMINATOR: [u8; 8] = [163, 52, 200, 231, 140, 3, 69, 186];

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

declare_id!("Fd4iwpPWaCU8BNwGQGtvvrcvG4Tfizq3RgLm8YLBJX6D");

/// One cNFT's Bubblegum Transfer arguments, in Bubblegum's own order.
#[derive(InstructionData)]
pub struct WithdrawArgs {
    pub root: [u8; 32],
    pub data_hash: [u8; 32],
    pub creator_hash: [u8; 32],
    pub nonce: u64,
    pub index: u32,
}

/// Two cNFTs' Bubblegum Transfer arguments, each followed by the number of
/// proof accounts that belong to it.
#[derive(InstructionData)]
pub struct WithdrawTwoArgs {
    pub root1: [u8; 32],
    pub data_hash1: [u8; 32],
    pub creator_hash1: [u8; 32],
    pub nonce1: u64,
    pub index1: u32,
    pub proof_1_length: u8,
    pub root2: [u8; 32],
    pub data_hash2: [u8; 32],
    pub creator_hash2: [u8; 32],
    pub nonce2: u64,
    pub index2: u32,
    pub proof_2_length: u8,
}

#[program]
mod quasar_cnft_vault {
    use super::*;

    /// Withdraw a single compressed NFT from the vault PDA. Only the
    /// authority stored by initialize_vault may sign this.
    ///
    /// The Bubblegum Transfer arguments arrive as instruction data; only the
    /// variable-length proof stays dynamic, as the remaining accounts.
    #[instruction(0)]
    pub fn withdraw_cnft(ctx: Ctx<WithdrawCnftAccountConstraints, WithdrawArgs>) -> Result<()> {
        instructions::handle_withdraw_cnft(ctx.accounts, &ctx.data)
    }

    /// Withdraw two compressed NFTs from the vault PDA in a single
    /// transaction. Only the authority stored by initialize_vault may sign
    /// this. The two proofs share the remaining-accounts region; the proof
    /// lengths say where to split it.
    #[instruction(1)]
    pub fn withdraw_two_cnfts(
        ctx: Ctx<WithdrawTwoCnftsAccountConstraints, WithdrawTwoArgs>,
    ) -> Result<()> {
        instructions::handle_withdraw_two_cnfts(ctx.accounts, &ctx.data)
    }

    /// Create the vault PDA and store the signer as its withdraw authority.
    #[instruction(2)]
    pub fn initialize_vault(mut ctx: Ctx<InitializeVaultAccountConstraints>) -> Result<()> {
        instructions::handle_initialize_vault(&mut ctx.accounts)
    }
}
