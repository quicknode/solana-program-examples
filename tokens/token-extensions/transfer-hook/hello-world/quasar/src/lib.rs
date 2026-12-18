#![no_std]

use {
    quasar_lang::{
        cpi::{Cpi, CpiAccount},
        pda::SignerSeeds,
        prelude::*,
        sysvar::RentSource,
    },
    quasar_spl::prelude::Token2022,
    solana_msg::sol_log,
};

declare_id!("jY5DfVksJT8Le38LCaQhz5USeiGu4rUeVSS8QRAMoba");

/// SPL Transfer Hook Interface discriminators (SHA-256 prefix).
/// Execute: sha256("spl-transfer-hook-interface:execute")[:8]
const EXECUTE_DISCRIMINATOR: [u8; 8] = [105, 37, 101, 197, 75, 251, 102, 26];

/// The ExtraAccountMetaList PDA of a mint: ["extra-account-metas", mint].
#[derive(Seeds)]
#[seeds(b"extra-account-metas", mint: Address)]
pub struct ExtraAccountMetas;

/// The decimals of the mint `initialize` creates.
#[derive(InstructionData)]
pub struct InitializeArgs {
    pub decimals: u8,
}

/// The data of the transfer hook interface's Execute instruction: the amount
/// being transferred.
#[derive(InstructionData)]
pub struct ExecuteArgs {
    pub amount: u64,
}

/// Demonstrates the TransferHook extension: a minimal hook that logs a
/// message during every token transfer. No extra accounts are required.
///
/// Every discriminator is 8 bytes wide, as the transfer hook interface's are.
#[program]
mod quasar_transfer_hook_hello_world {
    use super::*;

    /// Create a mint with the TransferHook extension pointing to this program.
    /// Custom discriminator (not part of the transfer hook interface).
    #[instruction([0, 0, 0, 0, 0, 0, 0, 1])]
    pub fn initialize(mut ctx: Ctx<InitializeAccountConstraints, InitializeArgs>) -> Result<()> {
        let decimals = ctx.data.decimals;
        handle_initialize(&mut ctx.accounts, decimals)
    }

    /// Create the ExtraAccountMetaList PDA (empty - no extra accounts).
    /// Discriminator = sha256("spl-transfer-hook-interface:initialize-extra-account-metas")[:8]
    #[instruction([43, 34, 13, 49, 167, 88, 235, 235])]
    pub fn initialize_extra_account_meta_list(
        mut ctx: Ctx<InitializeExtraAccountMetaListAccountConstraints>,
    ) -> Result<()> {
        handle_initialize_extra_account_meta_list(&mut ctx.accounts)
    }

    /// Transfer hook handler - called automatically by Token Extensions during transfers.
    /// Discriminator = sha256("spl-transfer-hook-interface:execute")[:8]
    #[instruction([105, 37, 101, 197, 75, 251, 102, 26])]
    pub fn transfer_hook(mut ctx: Ctx<TransferHookAccountConstraints, ExecuteArgs>) -> Result<()> {
        handle_transfer_hook(&mut ctx.accounts)
    }
}

// ---------------------------------------------------------------------------
// Initialize: create a mint with TransferHook extension
// ---------------------------------------------------------------------------

#[derive(Accounts)]
pub struct InitializeAccountConstraints {
    #[account(mut)]
    pub payer: Signer,
    #[account(mut)]
    pub mint_account: Signer,
    pub token_program: Program<Token2022>,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
fn handle_initialize(accounts: &mut InitializeAccountConstraints, decimals: u8) -> Result<()> {
    // Mint with TransferHook extension:
    //   165 (base account + padding) + 1 (account type) + 4 (TLV header) + 64 (extension) = 234
    let mint_size = 234;

    // 1. Create the account, rent exempt and owned by Token Extensions.
    quasar_lang::system::create(
        &accounts.system_program,
        &accounts.payer,
        &mut accounts.mint_account,
        mint_size,
        accounts.token_program.address(),
        None::<&SignerSeeds<'_, 0>>,
        &RentSource::new(None),
    )?;

    // 2. InitializeTransferHook extension
    // Layout: [36u8 (TransferHookExtension), 0u8 (Initialize),
    //          authority(32), program_id(32)]
    let mut ext_data = [0u8; 66];
    ext_data[0] = 36; // TokenInstruction::TransferHookExtension
    ext_data[1] = 0; // TransferHookInstruction::Initialize
    ext_data[2..34].copy_from_slice(accounts.payer.address().as_ref());
    ext_data[34..66].copy_from_slice(crate::ID.as_ref());

    Cpi::new(
        &accounts.token_program,
        [CpiAccount::writable(&mut accounts.mint_account)],
        ext_data,
    )
    .invoke()?;

    // 3. InitializeMint2: opcode 20
    let mut mint_data = [0u8; 67];
    mint_data[0] = 20;
    mint_data[1] = decimals;
    mint_data[2..34].copy_from_slice(accounts.payer.address().as_ref());
    mint_data[34] = 1; // has freeze authority
    mint_data[35..67].copy_from_slice(accounts.payer.address().as_ref());

    Cpi::new(
        &accounts.token_program,
        [CpiAccount::writable(&mut accounts.mint_account)],
        mint_data,
    )
    .invoke()
}

// ---------------------------------------------------------------------------
// InitializeExtraAccountMetaList: create the TLV account for extra accounts
// ---------------------------------------------------------------------------

#[derive(Accounts)]
pub struct InitializeExtraAccountMetaListAccountConstraints {
    #[account(mut)]
    pub payer: Signer,
    /// ExtraAccountMetaList PDA seeded by ["extra-account-metas", mint]
    #[account(mut, seeds(mint))]
    pub extra_account_meta_list: Pda<UncheckedAccount, ExtraAccountMetas>,
    pub mint: UncheckedAccount,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
fn handle_initialize_extra_account_meta_list(
    accounts: &mut InitializeExtraAccountMetaListAccountConstraints,
) -> Result<()> {
    // ExtraAccountMetaList with 0 extra accounts:
    //   [8 bytes: Execute discriminator]
    //   [4 bytes: data length = 4]
    //   [4 bytes: PodSlice count = 0]
    // Total = 16 bytes
    let meta_list_size = 16;

    // Create the PDA, rent exempt and owned by this program. The PDA signs
    // for its own creation.
    let signer =
        ExtraAccountMetas::seeds(&accounts.mint).with_bump(accounts.extra_account_meta_list.bump());
    quasar_lang::system::create(
        &accounts.system_program,
        &accounts.payer,
        &mut accounts.extra_account_meta_list,
        meta_list_size,
        &crate::ID,
        Some(&signer),
        &RentSource::new(None),
    )?;

    // Write the TLV data into the account, which this program now owns.
    let data = accounts.extra_account_meta_list.data_mut();
    // Execute discriminator (type tag in TLV)
    data[0..8].copy_from_slice(&EXECUTE_DISCRIMINATOR);
    // Data length: 4 bytes for the PodSlice count field
    data[8..12].copy_from_slice(&4u32.to_le_bytes());
    // PodSlice count: 0 entries
    data[12..16].copy_from_slice(&0u32.to_le_bytes());

    sol_log("Extra account meta list initialized");
    Ok(())
}

// ---------------------------------------------------------------------------
// TransferHook: the hook handler invoked during token transfers
// ---------------------------------------------------------------------------

#[derive(Accounts)]
pub struct TransferHookAccountConstraints {
    /// Source token account
    pub source_token: UncheckedAccount,
    /// Mint
    pub mint: UncheckedAccount,
    /// Destination token account
    pub destination_token: UncheckedAccount,
    /// Source token account owner
    pub owner: UncheckedAccount,
    /// ExtraAccountMetaList PDA
    pub extra_account_meta_list: UncheckedAccount,
}

#[inline(always)]
fn handle_transfer_hook(_accounts: &mut TransferHookAccountConstraints) -> Result<()> {
    // In production, verify the source token's TransferHookAccount.transferring
    // flag is set. The Token Extensions program sets this before invoking the hook
    // and clears it after, preventing standalone invocation.
    //
    // For this hello-world example, we simply log a message.
    sol_log("Hello Transfer Hook!");
    Ok(())
}
