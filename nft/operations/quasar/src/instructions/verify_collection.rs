use {
    crate::{MintAuthorityPda, state::Collection},
    quasar_lang::prelude::*,
    quasar_metadata::prelude::*,
    solana_msg::sol_log,
};

/// Accounts for verifying an NFT as part of a collection.
///
/// The Anchor version uses typed `MetadataAccount` / `MasterEditionAccount`
/// wrappers for owner and discriminant validation. Here they are
/// `UncheckedAccount`s, and the Metaplex program itself validates them
/// during the CPI.
#[derive(Accounts)]
pub struct VerifyCollectionMintAccountConstraints {
    /// The wallet that created the collection.
    #[account(mut)]
    pub authority: Signer,
    #[account(has_one(authority), seeds(collection_mint, bump = collection.bump()))]
    pub collection: Pda<Account<Collection>>,
    /// The NFT's metadata account (will be updated with verified=true).
    #[account(mut)]
    pub metadata: UncheckedAccount,
    /// PDA used as collection authority.
    #[account(seeds())]
    pub mint_authority: Pda<UncheckedAccount, MintAuthorityPda>,
    /// The collection mint.
    pub collection_mint: UncheckedAccount,
    /// The collection's metadata account. Writable: verifying a sized
    /// collection item increments the stored collection size.
    #[account(mut)]
    pub collection_metadata: UncheckedAccount,
    /// The collection's master edition account.
    pub collection_master_edition: UncheckedAccount,
    pub token_metadata_program: Program<MetadataProgram>,
}

/// Verifies the NFT's collection membership via a VerifySizedCollectionItem
/// CPI (the verify instruction for sized collections, whose collection NFT
/// carries `CollectionDetails::V1`) signed by the PDA collection authority.
#[inline(always)]
pub fn handle_verify_collection(
    accounts: &mut VerifyCollectionMintAccountConstraints,
) -> Result<()> {
    let signer = MintAuthorityPda::seeds().with_bump(accounts.mint_authority.bump());

    instructions::verify_sized_collection_item(
        &accounts.token_metadata_program,
        &mut accounts.metadata,
        &accounts.mint_authority,
        &accounts.authority, // payer
        &accounts.collection_mint,
        &mut accounts.collection_metadata,
        &accounts.collection_master_edition,
    )
    .invoke_signed(&signer)?;

    sol_log("Collection Verified!");
    Ok(())
}
