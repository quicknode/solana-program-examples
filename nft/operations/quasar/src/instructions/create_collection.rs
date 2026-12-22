use {
    super::{create_metadata_account_v3, create_nft_mint, create_token_account},
    crate::{MintAuthorityPda, state::Collection},
    quasar_lang::prelude::*,
    quasar_metadata::prelude::*,
    quasar_spl::prelude::*,
    solana_msg::sol_log,
};

/// Accounts for creating a collection NFT.
///
/// The PDA `["authority"]` acts as mint authority and update authority.
#[derive(Accounts)]
pub struct CreateCollectionAccountConstraints {
    #[account(mut)]
    pub user: Signer,
    /// The collection mint, created by the handler. It signs so it can be
    /// created at its address.
    #[account(mut)]
    pub mint: Signer,
    /// Records `user` as the wallet that may verify NFTs into this collection.
    #[account(init(payer = user), seeds(mint))]
    pub collection: Pda<Account<Collection>>,
    /// PDA used as mint authority and update authority.
    #[account(seeds())]
    pub mint_authority: Pda<UncheckedAccount, MintAuthorityPda>,
    /// Metadata PDA - created by the Metaplex program.
    #[account(mut)]
    pub metadata: UncheckedAccount,
    /// Master edition PDA - created by the Metaplex program.
    #[account(mut)]
    pub master_edition: UncheckedAccount,
    /// Token account to hold the collection NFT, created by the handler. It
    /// signs so it can be created at its address.
    #[account(mut)]
    pub destination: Signer,
    pub system_program: Program<SystemProgram>,
    pub token_program: Program<Token>,
    pub token_metadata_program: Program<MetadataProgram>,
    pub rent: Sysvar<Rent>,
}

/// Creates a collection NFT with caller-supplied metadata: mints one token,
/// then creates the metadata account (with sized collection details) and the
/// master edition, all signed by the PDA authority.
#[inline(always)]
pub fn handle_create_collection(
    accounts: &mut CreateCollectionAccountConstraints,
    name: &str,
    symbol: &str,
    uri: &str,
) -> Result<()> {
    let CreateCollectionAccountConstraints {
        user,
        mint,
        collection,
        mint_authority,
        metadata,
        master_edition,
        destination,
        system_program,
        token_program,
        token_metadata_program,
        rent,
    } = accounts;

    collection.set_inner(&Collection {
        authority: *user.address(),
        bump: collection.bump(),
    })?;

    let authority = *mint_authority.address();
    let signer = MintAuthorityPda::seeds().with_bump(mint_authority.bump());

    create_nft_mint(system_program, user, token_program, mint, &authority)?;
    create_token_account(
        system_program,
        user,
        token_program,
        destination,
        mint,
        user.address(),
    )?;

    // Mint 1 token (the collection NFT) to the destination.
    token::mint_to(token_program, mint, destination, mint_authority, 1u64)
        .invoke_signed(&signer)?;
    sol_log("Collection NFT minted!");

    // Create the metadata account, marked as a sized collection
    // (CollectionDetails::V1) so NFTs can be verified into it.
    create_metadata_account_v3(
        token_metadata_program,
        metadata,
        mint,
        mint_authority,
        user,
        system_program,
        rent,
        name,
        symbol,
        uri,
        None,
        true,
    )?
    .invoke_signed(&signer)?;
    sol_log("Metadata Account created!");

    // Create master edition.
    instructions::create_master_edition_v3(
        token_metadata_program,
        master_edition,
        mint,
        mint_authority, // update_authority
        mint_authority, // mint_authority
        user,           // payer
        metadata,
        token_program,
        system_program,
        rent,
        Some(0), // max_supply = 0 means unique 1/1
    )?
    .invoke_signed(&signer)?;
    sol_log("Master Edition Account created");

    Ok(())
}
