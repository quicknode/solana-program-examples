use anchor_lang::prelude::*;
use anchor_lang::system_program::{create_account, CreateAccount};
use anchor_spl::{
    token_2022::{
        initialize_mint2,
        spl_token_2022::{extension::ExtensionType, pod::PodMint},
        InitializeMint2,
    },
    token_interface::{
        mint_close_authority_initialize, non_transferable_mint_initialize,
        MintCloseAuthorityInitialize, NonTransferableMintInitialize, Token2022,
    },
};

declare_id!("4qR5HFbDMdPxL3fL3d98XiFe6miHQxcCFGzzzR9nx5DM");

#[program]
pub mod multiple_extensions {
    use super::*;

    // Creates one mint carrying two extensions: MintCloseAuthority, so the payer can
    // close the mint and reclaim its rent once supply is zero, and NonTransferable,
    // so the tokens it mints can never leave the account they are minted to.
    // Each extension is initialized by its own CPI, and all of them must come
    // before the mint itself is initialized.
    pub fn initialize(context: &mut Context<InitializeAccountConstraints>) -> Result<()> {
        // Calculate space required for mint and extension data
        let mint_size = ExtensionType::try_calculate_account_len::<PodMint>(&[
            ExtensionType::MintCloseAuthority,
            ExtensionType::NonTransferable,
        ])?;

        // Calculate minimum lamports required for size of mint account with extensions
        let lamports = Rent::get()?.try_minimum_balance(mint_size)?;

        // Invoke System Program to create new account with space for mint and extension data
        create_account(
            CpiContext::<_, 2>::new(
                context.accounts.system_program.address(),
                CreateAccount {
                    from: context.accounts.payer.cpi_handle_mut(),
                    to: context.accounts.mint_account.cpi_handle_mut(),
                },
            ),
            lamports,                                 // Lamports
            mint_size as u64,                         // Space
            context.accounts.token_program.address(), // Owner Program
        )?;

        // Initialize the MintCloseAuthority extension, naming the payer as close authority
        mint_close_authority_initialize(
            CpiContext::<_, 1>::new(
                context.accounts.token_program.address(),
                MintCloseAuthorityInitialize {
                    mint: context.accounts.mint_account.cpi_handle_mut(),
                },
            ),
            Some(context.accounts.payer.address()),
        )?;

        // Initialize the NonTransferable extension
        non_transferable_mint_initialize(CpiContext::<_, 1>::new(
            context.accounts.token_program.address(),
            NonTransferableMintInitialize {
                mint: context.accounts.mint_account.cpi_handle_mut(),
            },
        ))?;

        // Initialize the standard mint account data
        initialize_mint2(
            CpiContext::<_, 1>::new(
                context.accounts.token_program.address(),
                InitializeMint2 {
                    mint: context.accounts.mint_account.cpi_handle_mut(),
                },
            ),
            2,                                      // decimals
            context.accounts.payer.address(),       // mint authority
            Some(context.accounts.payer.address()), // freeze authority
        )?;
        Ok(())
    }
}

#[derive(Accounts)]
pub struct InitializeAccountConstraints {
    #[account(mut)]
    pub payer: Signer,
    #[account(mut)]
    pub mint_account: Signer,

    pub token_program: Program<Token2022>,
    pub system_program: Program<System>,
}
