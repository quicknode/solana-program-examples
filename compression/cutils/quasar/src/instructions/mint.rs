use {
    crate::{Bubblegum, bubblegum_types::encode_mint_to_collection_v1, *},
    quasar_lang::cpi::{Cpi, CpiAccount},
};

/// Maximum instruction data buffer: discriminator(8) + metadata overhead(~120) + URI.
const MAX_IX_DATA: usize = 400;

/// Accounts for minting a compressed NFT to a collection.
#[derive(Accounts)]
pub struct MintAccountConstraints {
    pub payer: Signer,
    /// Tree authority PDA (seeds checked by Bubblegum).
    #[account(mut)]
    pub tree_authority: UncheckedAccount,
    /// Owner of the newly minted cNFT.
    pub leaf_owner: UncheckedAccount,
    /// Delegate for the newly minted cNFT.
    pub leaf_delegate: UncheckedAccount,
    /// Merkle tree to mint into.
    #[account(mut)]
    pub merkle_tree: UncheckedAccount,
    /// Tree delegate (must be signer).
    pub tree_delegate: Signer,
    /// Collection authority (must be signer).
    pub collection_authority: Signer,
    /// Collection authority record PDA (or Bubblegum program address).
    pub collection_authority_record_pda: UncheckedAccount,
    /// Collection mint account.
    pub collection_mint: UncheckedAccount,
    /// Collection metadata account.
    #[account(mut)]
    pub collection_metadata: UncheckedAccount,
    /// Edition account for the collection.
    pub edition_account: UncheckedAccount,
    /// Bubblegum signer PDA.
    pub bubblegum_signer: UncheckedAccount,
    /// SPL Noop log wrapper.
    pub log_wrapper: UncheckedAccount,
    /// SPL Account Compression program.
    #[account(address = SPL_ACCOUNT_COMPRESSION_ID)]
    pub compression_program: UncheckedAccount,
    /// Token Metadata program.
    pub token_metadata_program: UncheckedAccount,
    /// mpl-bubblegum program.
    #[account(address = MPL_BUBBLEGUM_ID)]
    pub bubblegum_program: Program<Bubblegum>,
    pub system_program: Program<SystemProgram>,
}

pub fn handle_mint(accounts: &mut MintAccountConstraints, uri: &str) -> Result<()> {
    // The `ArrayString<256>` argument already caps the URI length and checks
    // its UTF-8 at the decode boundary; the CPI encoder consumes the raw bytes.
    let uri = uri.as_bytes();

    // Build CPI instruction data
    let mut ix_data = [0u8; MAX_IX_DATA];
    let ix_len = encode_mint_to_collection_v1(
        &mut ix_data,
        uri,
        accounts.collection_authority.address(),
        accounts.collection_mint.address(),
    );

    // Instruction accounts matching the MintToCollectionV1 layout.
    Cpi::new(
        &accounts.bubblegum_program,
        [
            CpiAccount::writable(&mut accounts.tree_authority),
            CpiAccount::readonly(&accounts.leaf_owner),
            CpiAccount::readonly(&accounts.leaf_delegate),
            CpiAccount::writable(&mut accounts.merkle_tree),
            CpiAccount::readonly(&accounts.payer).signer(),
            CpiAccount::readonly(&accounts.tree_delegate).signer(),
            CpiAccount::readonly(&accounts.collection_authority).signer(),
            CpiAccount::readonly(&accounts.collection_authority_record_pda),
            CpiAccount::readonly(&accounts.collection_mint),
            CpiAccount::writable(&mut accounts.collection_metadata),
            CpiAccount::readonly(&accounts.edition_account),
            CpiAccount::readonly(&accounts.bubblegum_signer),
            CpiAccount::readonly(&accounts.log_wrapper),
            CpiAccount::readonly(&accounts.compression_program),
            CpiAccount::readonly(&accounts.token_metadata_program),
            CpiAccount::readonly(&accounts.system_program),
        ],
        ix_data,
    )
    .with_data_len(ix_len)?
    .invoke()
}
