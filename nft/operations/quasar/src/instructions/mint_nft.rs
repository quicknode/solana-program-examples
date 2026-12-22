use {
    super::{create_metadata_account_v3, create_nft_mint, create_token_account},
    crate::MintAuthorityPda,
    quasar_lang::prelude::*,
    quasar_metadata::prelude::*,
    quasar_spl::prelude::*,
    solana_msg::sol_log,
};

/// Accounts for minting an individual NFT with a collection reference.
#[derive(Accounts)]
pub struct MintNftAccountConstraints {
    #[account(mut)]
    pub owner: Signer,
    /// The NFT mint, created by the handler. It signs so it can be created at
    /// its address.
    #[account(mut)]
    pub mint: Signer,
    /// Token account to hold the NFT, created by the handler. It signs so it
    /// can be created at its address.
    #[account(mut)]
    pub destination: Signer,
    /// Metadata PDA - created by the Metaplex program.
    #[account(mut)]
    pub metadata: UncheckedAccount,
    /// Master edition PDA - created by the Metaplex program.
    #[account(mut)]
    pub master_edition: UncheckedAccount,
    /// PDA used as mint authority and update authority.
    #[account(seeds())]
    pub mint_authority: Pda<UncheckedAccount, MintAuthorityPda>,
    /// The collection mint (must already exist).
    #[account(mut)]
    pub collection_mint: InterfaceAccount<Mint>,
    pub system_program: Program<SystemProgram>,
    pub token_program: Program<Token>,
    pub token_metadata_program: Program<MetadataProgram>,
    pub rent: Sysvar<Rent>,
}

/// Mints an NFT into the collection with caller-supplied metadata. The
/// collection reference starts unverified; call `verify_collection` to
/// verify it.
#[inline(always)]
pub fn handle_mint_nft(
    accounts: &mut MintNftAccountConstraints,
    name: &str,
    symbol: &str,
    uri: &str,
) -> Result<()> {
    let MintNftAccountConstraints {
        owner,
        mint,
        destination,
        metadata,
        master_edition,
        mint_authority,
        collection_mint,
        system_program,
        token_program,
        token_metadata_program,
        rent,
    } = accounts;

    let authority = *mint_authority.address();
    let signer = MintAuthorityPda::seeds().with_bump(mint_authority.bump());

    create_nft_mint(system_program, owner, token_program, mint, &authority)?;
    create_token_account(
        system_program,
        owner,
        token_program,
        destination,
        mint,
        owner.address(),
    )?;

    // Mint 1 token (the NFT) to the destination.
    token::mint_to(token_program, mint, destination, mint_authority, 1u64)
        .invoke_signed(&signer)?;
    sol_log("NFT minted!");

    // Create the metadata account with an unverified collection reference.
    let collection_mint_address = *collection_mint.address();
    create_metadata_account_v3(
        token_metadata_program,
        metadata,
        mint,
        mint_authority,
        owner,
        system_program,
        rent,
        name,
        symbol,
        uri,
        Some(&collection_mint_address),
        false,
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
        owner,          // payer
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
