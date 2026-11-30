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
    pub fn initialize(context: Context<InitializeAccountConstraints>) -> Result<()> {
        // Calculate space required for mint and extension data
        let mint_size = ExtensionType::try_calculate_account_len::<PodMint>(&[
            ExtensionType::MintCloseAuthority,
            ExtensionType::NonTransferable,
        ])?;

        // Calculate minimum lamports required for size of mint account with extensions
        let lamports = (Rent::get()?).minimum_balance(mint_size);

        // Invoke System Program to create new account with space for mint and extension data
        create_account(
            CpiContext::new(
                context.accounts.system_program.key(),
                CreateAccount {
                    from: context.accounts.payer.to_account_info(),
                    to: context.accounts.mint_account.to_account_info(),
                },
            ),
            lamports,                              // Lamports
            mint_size as u64,                      // Space
            &context.accounts.token_program.key(), // Owner Program
        )?;

        // Initialize the MintCloseAuthority extension, naming the payer as close authority
        mint_close_authority_initialize(
            CpiContext::new(
                context.accounts.token_program.key(),
                MintCloseAuthorityInitialize {
                    token_program_id: context.accounts.token_program.to_account_info(),
                    mint: context.accounts.mint_account.to_account_info(),
                },
            ),
            Some(&context.accounts.payer.key()),
        )?;

        // Initialize the NonTransferable extension
        non_transferable_mint_initialize(CpiContext::new(
            context.accounts.token_program.key(),
            NonTransferableMintInitialize {
                token_program_id: context.accounts.token_program.to_account_info(),
                mint: context.accounts.mint_account.to_account_info(),
            },
        ))?;

        // Initialize the standard mint account data
        initialize_mint2(
            CpiContext::new(
                context.accounts.token_program.key(),
                InitializeMint2 {
                    mint: context.accounts.mint_account.to_account_info(),
                },
            ),
            2,                                   // decimals
            &context.accounts.payer.key(),       // mint authority
            Some(&context.accounts.payer.key()), // freeze authority
        )?;
        Ok(())
    }
}

#[derive(Accounts)]
pub struct InitializeAccountConstraints<'info> {
    #[account(mut)]
    pub payer: Signer<'info>,
    #[account(mut)]
    pub mint_account: Signer<'info>,

    pub token_program: Program<'info, Token2022>,
    pub system_program: Program<'info, System>,
}
