use {
    quasar_lang::{
        cpi::{Cpi, CpiAccount},
        pda::SignerSeeds,
        prelude::*,
        sysvar::RentSource,
        wrapper::ProgramId,
    },
    quasar_metadata::prelude::*,
    quasar_spl::prelude::*,
    solana_msg::sol_log,
};

/// Size of a classic SPL Token mint.
const MINT_LEN: usize = 82;

/// SPL Token `InitializeMint2`.
const INITIALIZE_MINT_2: u8 = 20;

/// Decimals of the new mint.
const DECIMALS: u8 = 9;

/// Accounts for creating a new token mint with Metaplex metadata.
#[derive(Accounts)]
pub struct CreateTokenAccountConstraints {
    #[account(mut)]
    pub payer: Signer,
    /// The new mint. It signs so it can be created at its address.
    // The mint is created by hand: Quasar 0.2.0's `mint(..)` constraint
    // always leaves the freeze authority unset, and this mint has one.
    #[account(mut)]
    pub mint_account: Signer,
    /// The metadata PDA - created by the Metaplex program.
    #[account(mut)]
    pub metadata_account: UncheckedAccount,
    pub token_program: Program<Token>,
    pub token_metadata_program: Program<MetadataProgram>,
    pub system_program: Program<SystemProgram>,
    pub rent: Sysvar<Rent>,
}

#[inline(always)]
pub fn handle_create_token(
    accounts: CreateTokenAccountConstraints,
    token_name: &str,
    token_symbol: &str,
    token_uri: &str,
) -> Result<()> {
    let CreateTokenAccountConstraints {
        payer,
        mut mint_account,
        metadata_account,
        token_program,
        token_metadata_program,
        system_program,
        rent,
    } = accounts;

    // Create the mint, rent exempt and owned by SPL Token, then initialize it
    // with the payer as mint authority and freeze authority.
    quasar_lang::system::create(
        &system_program,
        &payer,
        &mut mint_account,
        MINT_LEN,
        &Token::ID,
        None::<&SignerSeeds<'_, 0>>,
        &RentSource::new(None),
    )?;
    let mut data = [0u8; 67];
    data[0] = INITIALIZE_MINT_2;
    data[1] = DECIMALS;
    data[2..34].copy_from_slice(payer.address().as_ref());
    data[34] = 1; // The freeze authority is set.
    data[35..67].copy_from_slice(payer.address().as_ref());
    Cpi::new(
        &token_program,
        [CpiAccount::writable(&mut mint_account)],
        data,
    )
    .invoke()?;

    sol_log("Creating metadata account");
    metadata_account.init_metadata(
        &token_metadata_program,
        &mint_account,
        &payer, // mint_authority
        &payer, // payer
        &payer, // update_authority
        &system_program,
        &rent,
        instructions::Data {
            name: token_name,
            symbol: token_symbol,
            uri: token_uri,
            seller_fee_basis_points: 0,
        },
        false, // is_mutable
        true,  // update_authority_is_signer
    )?;

    sol_log("Token created successfully.");
    Ok(())
}
