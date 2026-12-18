#![no_std]

use {
    quasar_lang::{
        cpi::{Cpi, CpiAccount},
        pda::SignerSeeds,
        prelude::*,
        sysvar::RentSource,
        wrapper::ProgramId,
        zeropod::ArrayString,
    },
    quasar_metadata::prelude::*,
    quasar_spl::prelude::*,
    solana_msg::sol_log,
};

declare_id!("52quezNUzc1Ej6Jh6L4bvtxPW8j6TEFHuLVAWiFvdnsc");

/// Sizes of a classic SPL Token mint and token account.
const MINT_LEN: usize = 82;
const TOKEN_ACCOUNT_LEN: usize = 165;

/// SPL Token `InitializeAccount3` and `InitializeMint2`.
const INITIALIZE_ACCOUNT_3: u8 = 18;
const INITIALIZE_MINT_2: u8 = 20;

/// The NFT's Metaplex metadata. Capacities follow the Metaplex Token Metadata
/// limits: name <= 32, symbol <= 10, uri <= 200 bytes. Instruction data has
/// one size in Quasar 0.2, so each string is a `u32` length followed by all
/// of its room.
#[derive(InstructionData)]
pub struct NftMetadataArgs {
    pub nft_name: ArrayString<32>,
    pub nft_symbol: ArrayString<10>,
    pub nft_uri: ArrayString<200>,
}

/// NFT minter: creates a mint (decimals = 0), mints 1 token, creates Metaplex
/// metadata and master edition in a single instruction.
#[program]
mod quasar_nft_minter {
    use super::*;

    #[instruction(0)]
    pub fn mint_nft(ctx: Ctx<MintNftAccountConstraints, NftMetadataArgs>) -> Result<()> {
        let NftMetadataArgs {
            nft_name,
            nft_symbol,
            nft_uri,
        } = ctx.data;
        handle_mint_nft(ctx.accounts, &nft_name, &nft_symbol, &nft_uri)
    }
}

/// All accounts needed to mint an NFT in one transaction.
// The mint and its token account are created by hand in the handler: Quasar
// 0.2.0's `mint(..)` constraint always leaves the freeze authority unset, and
// this mint has one. A `token(..)` constraint would create the token account
// before the handler runs, when the mint does not exist yet.
#[derive(Accounts)]
pub struct MintNftAccountConstraints {
    #[account(mut)]
    pub payer: Signer,

    /// Metadata PDA - created by the Metaplex program.
    #[account(mut)]
    pub metadata_account: UncheckedAccount,

    /// Master edition PDA - created by the Metaplex program.
    #[account(mut)]
    pub edition_account: UncheckedAccount,

    /// NFT mint (decimals = 0). It signs so it can be created at its address.
    #[account(mut)]
    pub mint_account: Signer,

    /// Token account holding the NFT. It signs so it can be created at its
    /// address.
    #[account(mut)]
    pub associated_token_account: Signer,

    pub token_program: Program<Token>,
    pub token_metadata_program: Program<MetadataProgram>,
    pub system_program: Program<SystemProgram>,
    pub rent: Sysvar<Rent>,
}

#[inline(always)]
fn handle_mint_nft(
    accounts: MintNftAccountConstraints,
    nft_name: &str,
    nft_symbol: &str,
    nft_uri: &str,
) -> Result<()> {
    let MintNftAccountConstraints {
        payer,
        metadata_account,
        edition_account,
        mut mint_account,
        mut associated_token_account,
        token_program,
        token_metadata_program,
        system_program,
        rent,
    } = accounts;
    let no_seeds = None::<&SignerSeeds<'_, 0>>;
    let rent_source = RentSource::new(None);

    // 1. Create the mint, with the payer as mint authority and freeze
    //    authority, and the payer's token account for it.
    quasar_lang::system::create(
        &system_program,
        &payer,
        &mut mint_account,
        MINT_LEN,
        &Token::ID,
        no_seeds,
        &rent_source,
    )?;
    let mut data = [0u8; 67];
    data[0] = INITIALIZE_MINT_2;
    data[1] = 0; // decimals
    data[2..34].copy_from_slice(payer.address().as_ref());
    data[34] = 1; // The freeze authority is set.
    data[35..67].copy_from_slice(payer.address().as_ref());
    Cpi::new(
        &token_program,
        [CpiAccount::writable(&mut mint_account)],
        data,
    )
    .invoke()?;

    quasar_lang::system::create(
        &system_program,
        &payer,
        &mut associated_token_account,
        TOKEN_ACCOUNT_LEN,
        &Token::ID,
        no_seeds,
        &rent_source,
    )?;
    let mut data = [0u8; 33];
    data[0] = INITIALIZE_ACCOUNT_3;
    data[1..33].copy_from_slice(payer.address().as_ref());
    Cpi::new(
        &token_program,
        [
            CpiAccount::writable(&mut associated_token_account),
            CpiAccount::readonly(&mint_account),
        ],
        data,
    )
    .invoke()?;

    // 2. Mint one token to the token account.
    sol_log("Minting token");
    token::mint_to(
        &token_program,
        &mut mint_account,
        &mut associated_token_account,
        &payer,
        1u64,
    )
    .invoke()?;

    // 3. Create the Metaplex metadata account.
    sol_log("Creating metadata account");
    let mut metadata_account = metadata_account.init_metadata(
        &token_metadata_program,
        &mint_account,
        &payer, // mint_authority
        &payer, // payer
        &payer, // update_authority
        &system_program,
        &rent,
        instructions::Data {
            name: nft_name,
            symbol: nft_symbol,
            uri: nft_uri,
            seller_fee_basis_points: 0,
        },
        false, // is_mutable
        true,  // update_authority_is_signer
    )?;

    // 4. Create the master edition (makes it a verified NFT).
    sol_log("Creating master edition account");
    edition_account.init_master_edition(
        &token_metadata_program,
        &mut mint_account,
        &payer, // update_authority
        &payer, // mint_authority
        &payer, // payer
        &mut metadata_account,
        &token_program,
        &system_program,
        &rent,
        None, // max_supply = unlimited
    )?;

    sol_log("NFT minted successfully.");
    Ok(())
}
