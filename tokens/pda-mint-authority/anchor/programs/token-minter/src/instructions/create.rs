// In this example the same PDA is used as both the address of the mint account and the mint authority
// This is to demonstrate that the same PDA can be used for both the address of an account and CPI signing
use {
    anchor_lang::prelude::*,
    anchor_lang::system_program::{
        allocate, assign, create_account, transfer, Allocate, Assign, CreateAccount, Transfer,
    },
    anchor_spl::{
        metadata::{
            create_metadata_accounts_v3, mpl_token_metadata::types::DataV2,
            CreateMetadataAccountsV3, Metadata,
        },
        token::{initialize_mint2, spl_token::state::Mint as MintState, InitializeMint2, Token},
    },
    // `Mint::LEN` comes from `Pack`, which anchor-spl does not re-export.
    solana_program_pack::Pack,
};

use crate::errors::TokenMinterError;

/// The loader that owns every upgradeable program and its `ProgramData`
/// account.
pub const UPGRADEABLE_LOADER_ID: Address =
    anchor_lang::address!("BPFLoaderUpgradeab1e11111111111111111111111");

/// Layout of a `ProgramData` account: a 4-byte tag, the 8-byte slot of the
/// last deploy, a 1-byte flag saying whether there is an upgrade authority,
/// then the authority's 32-byte address.
const PROGRAM_DATA_TAG: [u8; 4] = [3, 0, 0, 0];
const HAS_UPGRADE_AUTHORITY_OFFSET: usize = 12;
const UPGRADE_AUTHORITY_OFFSET: usize = 13;
const UPGRADE_AUTHORITY_END: usize = UPGRADE_AUTHORITY_OFFSET + 32;

#[derive(Accounts)]
pub struct CreateTokenAccountConstraints {
    /// Pays the rent and must be the program's upgrade authority
    #[account(mut)]
    pub payer: Signer,

    /// This program's `ProgramData` account, which the loader keeps at the
    /// address derived from the program's address. It stores the program's
    /// upgrade authority.
    /// CHECK: the seeds pin the address; the handler checks the owner and
    /// reads the upgrade authority.
    #[account(
        seeds = [crate::ID.as_ref()],
        bump,
        seeds::program = UPGRADEABLE_LOADER_ID,
    )]
    pub program_data: UncheckedAccount,

    // Create mint account. The same PDA is both the account's address and its
    // mint/freeze authority, which is the point of this example, and which v2
    // cannot express as an `init` constraint: `mint::authority` has to name a
    // sibling field, and referencing the account being initialized is rejected
    // at macro-expansion time. So the mint is created by hand in
    // `handle_create_token` below.
    /// CHECK: created and initialized as a mint by this instruction.
    #[account(
        mut,
        seeds = [b"mint"],
        bump,
    )]
    pub mint_account: UncheckedAccount,

    /// CHECK: Validate address by deriving pda
    #[account(
        mut,
        seeds = [b"metadata", token_metadata_program.address().as_ref(), mint_account.address().as_ref()],
        bump,
        seeds::program = token_metadata_program.address(),
    )]
    pub metadata_account: UncheckedAccount,

    pub token_program: Program<Token>,
    pub token_metadata_program: Program<Metadata>,
    pub system_program: Program<System>,
    pub rent: Sysvar<Rent>,
}

pub fn handle_create_token(
    context: &mut Context<CreateTokenAccountConstraints>,
    token_name: String,
    token_symbol: String,
    token_uri: String,
) -> Result<()> {
    // The token's name, symbol and URI are set once and the program has no
    // instruction to change them. Only the wallet that can upgrade the
    // program may create the token: that wallet already controls the
    // program's code, so this trusts nobody new. Without this check the first
    // wallet to call would choose the name, symbol and URI.
    let program_data = context.accounts.program_data.account();
    require!(
        program_data.owned_by(&UPGRADEABLE_LOADER_ID),
        TokenMinterError::NotUpgradeAuthority
    );
    let data = program_data.try_borrow()?;
    require!(
        data.len() >= UPGRADE_AUTHORITY_END
            && data[..PROGRAM_DATA_TAG.len()] == PROGRAM_DATA_TAG
            && data[HAS_UPGRADE_AUTHORITY_OFFSET] == 1
            && data[UPGRADE_AUTHORITY_OFFSET..UPGRADE_AUTHORITY_END]
                == *context.accounts.payer.address().as_ref(),
        TokenMinterError::NotUpgradeAuthority
    );
    drop(data);

    // PDA signer seeds
    let signer_seeds: &[&[&[u8]]] = &[&[b"mint", &[context.bumps.mint_account]]];

    msg!("Creating mint account");

    // Allocate and initialize the mint, naming the mint PDA as both mint and
    // freeze authority. The System Program CPIs that create the account are
    // signed by the PDA because the PDA is the account being created.
    let mint_address = *context.accounts.mint_account.address();
    let lamports = Rent::get()?.try_minimum_balance(MintState::LEN)?;
    let lamports_already_held = context.accounts.mint_account.account().lamports();
    if lamports_already_held == 0 {
        create_account(
            CpiContext::<_, 2>::new(
                context.accounts.system_program.address(),
                CreateAccount {
                    from: context.accounts.payer.cpi_handle_mut(),
                    to: context.accounts.mint_account.cpi_handle_mut(),
                },
            )
            .with_signer(signer_seeds),
            lamports,
            MintState::LEN as u64,
            context.accounts.token_program.address(),
        )?;
    } else {
        // Anyone can send lamports to the mint address before the mint exists,
        // and `CreateAccount` refuses an address that holds lamports. Top the
        // address up to the rent minimum, then `Allocate` and `Assign` it,
        // which together do the same as `CreateAccount`.
        let lamports_missing = lamports.saturating_sub(lamports_already_held);
        if lamports_missing > 0 {
            transfer(
                CpiContext::<_, 2>::new(
                    context.accounts.system_program.address(),
                    Transfer {
                        from: context.accounts.payer.cpi_handle_mut(),
                        to: context.accounts.mint_account.cpi_handle_mut(),
                    },
                ),
                lamports_missing,
            )?;
        }
        allocate(
            CpiContext::<_, 1>::new(
                context.accounts.system_program.address(),
                Allocate {
                    account_to_allocate: context.accounts.mint_account.cpi_handle_mut(),
                },
            )
            .with_signer(signer_seeds),
            MintState::LEN as u64,
        )?;
        assign(
            CpiContext::<_, 1>::new(
                context.accounts.system_program.address(),
                Assign {
                    account_to_assign: context.accounts.mint_account.cpi_handle_mut(),
                },
            )
            .with_signer(signer_seeds),
            context.accounts.token_program.address(),
        )?;
    }

    initialize_mint2(
        CpiContext::<_, 1>::new(
            context.accounts.token_program.address(),
            InitializeMint2 {
                mint: context.accounts.mint_account.cpi_handle_mut(),
            },
        ),
        9,
        &mint_address,
        Some(&mint_address),
    )?;

    msg!("Creating metadata account");

    // Cross Program Invocation (CPI) signed by PDA
    // Invoking the create_metadata_account_v3 instruction on the token metadata program
    create_metadata_accounts_v3(
        CpiContext::<_, 6>::new(
            context.accounts.token_metadata_program.address(),
            CreateMetadataAccountsV3 {
                metadata: context.accounts.metadata_account.cpi_handle_mut(),
                mint: context.accounts.mint_account.cpi_handle(),
                mint_authority: context.accounts.mint_account.cpi_handle(), // PDA is mint authority
                update_authority: context.accounts.mint_account.cpi_handle(), // PDA is update authority
                payer: context.accounts.payer.cpi_handle_mut(),
                system_program: context.accounts.system_program.cpi_handle(),
                update_authority_is_signer: true,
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
        None,  // Collection details
    )?;

    msg!("Token created successfully.");

    Ok(())
}
