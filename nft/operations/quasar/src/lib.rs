#![no_std]

use quasar_lang::{prelude::*, zeropod::ArrayString};

pub mod instructions;
pub use instructions::{
    CreateCollectionAccountConstraints, MintNftAccountConstraints,
    VerifyCollectionMintAccountConstraints,
};
pub mod state;

declare_id!("3EMcczaGi9ivdLxvvFwRbGYeEUEHpGwabXegARw4jLxa");

/// Marker carrying the seeds for the shared PDA mint authority used as
/// both mint and update authority. A field checks it with
/// `Pda<UncheckedAccount, MintAuthorityPda>` and `seeds()`.
#[derive(Seeds)]
#[seeds(b"authority")]
pub struct MintAuthorityPda;

/// Metadata for a collection or an NFT. Capacities follow the Metaplex Token
/// Metadata limits: name <= 32, symbol <= 10, uri <= 200 bytes, so oversized
/// values are rejected at instruction decoding. Instruction data has one size
/// in Quasar 0.2, so each string is a `u32` length followed by all of its
/// room.
#[derive(InstructionData)]
pub struct MetadataArgs {
    pub name: ArrayString<32>,
    pub symbol: ArrayString<10>,
    pub uri: ArrayString<200>,
}

/// NFT operations: create a collection, mint NFTs into it, and verify
/// collection membership.
///
/// Uses a PDA (`["authority"]`) as the mint authority and update authority
/// for both the collection and individual NFTs.
#[program]
mod quasar_nft_operations {
    use super::*;

    /// Create a collection NFT: mint, metadata, and master edition.
    #[instruction(0)]
    pub fn create_collection(
        mut ctx: Ctx<CreateCollectionAccountConstraints, MetadataArgs>,
    ) -> Result<()> {
        let MetadataArgs { name, symbol, uri } = ctx.data;
        instructions::handle_create_collection(&mut ctx.accounts, &name, &symbol, &uri)
    }

    /// Mint an individual NFT with an unverified reference to the collection.
    #[instruction(1)]
    pub fn mint_nft(mut ctx: Ctx<MintNftAccountConstraints, MetadataArgs>) -> Result<()> {
        let MetadataArgs { name, symbol, uri } = ctx.data;
        instructions::handle_mint_nft(&mut ctx.accounts, &name, &symbol, &uri)
    }

    /// Verify the NFT as a member of the collection. Only the wallet that
    /// created the collection may call this.
    #[instruction(2)]
    pub fn verify_collection(mut ctx: Ctx<VerifyCollectionMintAccountConstraints>) -> Result<()> {
        instructions::handle_verify_collection(&mut ctx.accounts)
    }
}
