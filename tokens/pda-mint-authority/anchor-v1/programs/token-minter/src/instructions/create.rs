// In this example the same PDA is used as both the address of the mint account and the mint authority
// This is to demonstrate that the same PDA can be used for both the address of an account and CPI signing
use {
    crate::errors::TokenMinterError,
    anchor_lang::prelude::*,
    anchor_lang::solana_program::bpf_loader_upgradeable,
    anchor_spl::{
        metadata::{
            create_metadata_accounts_v3, mpl_token_metadata::types::DataV2,
            CreateMetadataAccountsV3, Metadata,
        },
        token::{Mint, Token},
    },
};

#[derive(Accounts)]
pub struct CreateTokenAccountConstraints<'info> {
    /// Pays the rent and must be the program's upgrade authority
    #[account(mut)]
    pub payer: Signer<'info>,

    /// This program's `ProgramData` account, which the loader keeps at the
    /// address derived from the program's address. It stores the program's
    /// upgrade authority.
    #[account(
        seeds = [crate::ID.as_ref()],
        bump,
        seeds::program = bpf_loader_upgradeable::ID,
    )]
    pub program_data: Account<'info, ProgramData>,

    // Create mint account
    // Same PDA as address of the account and mint/freeze authority
    #[account(
        init,
        seeds = [b"mint"],
        bump,
        payer = payer,
        mint::decimals = 9,
        mint::authority = mint_account.key(),
        mint::freeze_authority = mint_account.key(),

    )]
    pub mint_account: Account<'info, Mint>,

    /// CHECK: Validate address by deriving pda
    #[account(
        mut,
        seeds = [b"metadata", token_metadata_program.key().as_ref(), mint_account.key().as_ref()],
        bump,
        seeds::program = token_metadata_program.key(),
    )]
    pub metadata_account: UncheckedAccount<'info>,

    pub token_program: Program<'info, Token>,
    pub token_metadata_program: Program<'info, Metadata>,
    pub system_program: Program<'info, System>,
    pub rent: Sysvar<'info, Rent>,
}

pub fn handle_create_token(
    context: Context<CreateTokenAccountConstraints>,
    token_name: String,
    token_symbol: String,
    token_uri: String,
) -> Result<()> {
    // The token's name, symbol and URI are set once and the program has no
    // instruction to change them. Only the wallet that can upgrade the
    // program may create the token: that wallet already controls the
    // program's code, so this trusts nobody new. Without this check the first
    // wallet to call would choose the name, symbol and URI.
    require!(
        context.accounts.program_data.upgrade_authority_address
            == Some(context.accounts.payer.key()),
        TokenMinterError::NotUpgradeAuthority
    );

    msg!("Creating metadata account");

    // PDA signer seeds
    let signer_seeds: &[&[&[u8]]] = &[&[b"mint", &[context.bumps.mint_account]]];

    // Cross Program Invocation (CPI) signed by PDA
    // Invoking the create_metadata_account_v3 instruction on the token metadata program
    create_metadata_accounts_v3(
        CpiContext::new(
            context.accounts.token_metadata_program.key(),
            CreateMetadataAccountsV3 {
                metadata: context.accounts.metadata_account.to_account_info(),
                mint: context.accounts.mint_account.to_account_info(),
                mint_authority: context.accounts.mint_account.to_account_info(), // PDA is mint authority
                update_authority: context.accounts.mint_account.to_account_info(), // PDA is update authority
                payer: context.accounts.payer.to_account_info(),
                system_program: context.accounts.system_program.to_account_info(),
                rent: context.accounts.rent.to_account_info(),
            },
        )
        .with_signer(signer_seeds),
        DataV2 {
            name: token_name,
            symbol: token_symbol,
            uri: token_uri,
            seller_fee_basis_points: 0,
            creators: None,
            collection: None,
            uses: None,
        },
        false, // Is mutable
        true,  // Update authority is signer
        None,  // Collection details
    )?;

    msg!("Token created successfully.");

    Ok(())
}
