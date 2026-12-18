#![no_std]

use {
    quasar_lang::{prelude::*, sysvar::RentSource, wrapper::ProgramId},
    quasar_spl::prelude::Token2022,
    solana_msg::sol_log,
};

declare_id!("FjcHckEgXcBhFmSGai3FRpDLiT6hbpV893n8iTxVd81g");

/// SPL Transfer Hook Interface discriminators (SHA-256 prefix).
const EXECUTE_DISCRIMINATOR: [u8; 8] = [105, 37, 101, 197, 75, 251, 102, 26];

/// The ExtraAccountMetaList PDA of a mint: ["extra-account-metas", mint].
#[derive(Seeds)]
#[seeds(b"extra-account-metas", mint: Address)]
pub struct ExtraAccountMetas;

/// The counter PDA of a token: ["counter", mint].
#[derive(Seeds)]
#[seeds(b"counter", mint: Address)]
pub struct CounterPda;

/// The data of the transfer hook interface's Execute instruction: the amount
/// being transferred.
#[derive(InstructionData)]
pub struct ExecuteArgs {
    pub amount: u64,
}

/// Transfer hook that charges a SOL fee proportional to the token transfer
/// amount. Uses a delegate PDA to transfer wrapped SOL from the sender's
/// WSOL token account to a fee collection account.
///
/// In this Quasar version, the core logic demonstrates the delegate-based
/// fee charging pattern with a transfer counter and amount validation.
/// The actual WSOL CPI is simplified since Token-1 CPI from Quasar would
/// require extensive manual instruction encoding.
///
/// Every discriminator is 8 bytes wide, as the transfer hook interface's are.
#[program]
mod quasar_transfer_hook_cost {
    use super::*;

    /// Create the ExtraAccountMetaList PDA and the counter PDA.
    /// Discriminator = sha256("spl-transfer-hook-interface:initialize-extra-account-metas")[:8]
    #[instruction([43, 34, 13, 49, 167, 88, 235, 235])]
    pub fn initialize_extra_account_meta_list(
        mut ctx: Ctx<InitializeExtraAccountMetaListAccountConstraints>,
    ) -> Result<()> {
        handle_initialize_extra_account_meta_list(&mut ctx.accounts)
    }

    /// Transfer hook handler - validates the amount and increments the counter.
    /// In the full version, this would also charge a WSOL fee via delegate.
    /// Discriminator = sha256("spl-transfer-hook-interface:execute")[:8]
    #[instruction([105, 37, 101, 197, 75, 251, 102, 26])]
    pub fn transfer_hook(mut ctx: Ctx<TransferHookAccountConstraints, ExecuteArgs>) -> Result<()> {
        let amount = ctx.data.amount;
        handle_transfer_hook(&mut ctx.accounts, amount)
    }
}

// ---------------------------------------------------------------------------
// InitializeExtraAccountMetaList
// ---------------------------------------------------------------------------

#[derive(Accounts)]
pub struct InitializeExtraAccountMetaListAccountConstraints {
    #[account(mut)]
    pub payer: Signer,
    #[account(mut, seeds(mint))]
    pub extra_account_meta_list: Pda<UncheckedAccount, ExtraAccountMetas>,
    pub mint: UncheckedAccount,
    #[account(mut, seeds(mint))]
    pub counter_account: Pda<UncheckedAccount, CounterPda>,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
fn handle_initialize_extra_account_meta_list(
    accounts: &mut InitializeExtraAccountMetaListAccountConstraints,
) -> Result<()> {
    // Create ExtraAccountMetaList PDA with 1 extra account: counter
    let meta_list_size = 51;
    let rent = RentSource::new(None);

    // Create the list, rent exempt and owned by this program. The PDA signs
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
        &rent,
    )?;

    // Write TLV data
    let data = accounts.extra_account_meta_list.data_mut();
    data[0..8].copy_from_slice(&EXECUTE_DISCRIMINATOR);
    data[8..12].copy_from_slice(&39u32.to_le_bytes());
    data[12..16].copy_from_slice(&1u32.to_le_bytes());

    // ExtraAccountMeta: counter PDA with seeds = [Literal("counter"), the mint]
    data[16] = 1;
    let mut config = [0u8; 32];
    // Seeds for the counter, packed the way the Token Extensions program
    // reads them: a literal (type 1, length, bytes), then the address of
    // the account at index 1 of the transfer, the mint (type 3, index).
    config[0] = 1; // seed type: literal
    config[1] = 7; // literal length
    config[2..9].copy_from_slice(b"counter");
    config[9] = 3; // seed type: account address
    config[10] = 1; // account index: the mint
    data[17..49].copy_from_slice(&config);
    data[49] = 0;
    data[50] = 1; // writable

    // Create counter PDA: an 8-byte header, then the count as a u64. A
    // one-byte count would reach 255, and the hook would then fail on every
    // transfer.
    let counter_size = 16;
    let counter_signer =
        CounterPda::seeds(&accounts.mint).with_bump(accounts.counter_account.bump());
    quasar_lang::system::create(
        &accounts.system_program,
        &accounts.payer,
        &mut accounts.counter_account,
        counter_size,
        &crate::ID,
        Some(&counter_signer),
        &rent,
    )?;

    sol_log("Transfer cost hook initialized");
    Ok(())
}

// ---------------------------------------------------------------------------
// TransferHook
// ---------------------------------------------------------------------------

#[derive(Accounts)]
pub struct TransferHookAccountConstraints {
    pub source_token: UncheckedAccount,
    pub mint: UncheckedAccount,
    pub destination_token: UncheckedAccount,
    pub owner: UncheckedAccount,
    pub extra_account_meta_list: UncheckedAccount,
    #[account(mut)]
    pub counter_account: UncheckedAccount,
}

#[inline(always)]
fn handle_transfer_hook(accounts: &mut TransferHookAccountConstraints, amount: u64) -> Result<()> {
    // Fail unless the Token Extensions program is running this hook for a
    // transfer out of `source_token`.
    check_is_transferring(
        &accounts.source_token,
        accounts.mint.address(),
        accounts.owner.address(),
    )?;

    // Validate amount
    if amount > 50 {
        sol_log("Warning: large transfer amount");
    }

    // Increment transfer counter
    // The counter is this token's `counter` account. The hook writes to it,
    // so any other account of this program passed here, such as a mint's
    // ExtraAccountMetaList, would have its bytes overwritten. The seeds are checked here, after the transfer check, so
    // a call outside a transfer fails with that error first.
    let (counter_pda, _) = CounterPda::seeds(&accounts.mint).canonical(&crate::ID)?;
    if accounts.counter_account.address() != &counter_pda {
        return Err(ProgramError::InvalidSeeds);
    }
    if accounts.counter_account.owner() != &crate::ID {
        return Err(ProgramError::IllegalOwner);
    }

    let data = accounts.counter_account.data_mut();

    if data.len() < 16 {
        return Err(ProgramError::AccountDataTooSmall);
    }

    let mut counter_bytes = [0u8; 8];
    counter_bytes.copy_from_slice(&data[8..16]);
    let new_counter = u64::from_le_bytes(counter_bytes)
        .checked_add(1)
        .ok_or(ProgramError::ArithmeticOverflow)?;
    data[8..16].copy_from_slice(&new_counter.to_le_bytes());

    // In the full Anchor version, this would also:
    // 1. Transfer WSOL from sender's ATA to delegate's ATA
    //    using the delegate PDA as the authority
    // 2. The WSOL amount equals the token transfer amount
    // This requires several additional accounts (WSOL mint,
    // token program, ATA program, delegate PDA, and both ATAs).

    sol_log("Transfer cost hook: counter incremented");
    Ok(())
}

// ---------------------------------------------------------------------------
// Only the Token Extensions program, during a transfer, may run the hook
// ---------------------------------------------------------------------------

/// Errors with the same codes as the Anchor versions of this program, which
/// number their variants from 6000.
#[error_code]
pub enum TransferError {
    /// The amount is too big. Unused here; it keeps the codes below the same
    /// as the Anchor versions'.
    AmountTooBig,
    /// The source token account is not in the middle of a transfer (6001).
    IsNotCurrentlyTransferring,
}

/// Layout of a Token Extensions token account: the mint's address, the
/// owner's address, and the rest of the 165 base bytes; one byte saying the
/// account is a token account; then the extensions, each a 2-byte type, a
/// 2-byte length and its data.
const TOKEN_ACCOUNT_MINT_END: usize = 32;
const TOKEN_ACCOUNT_OWNER_END: usize = 64;
const TOKEN_ACCOUNT_BASE_LENGTH: usize = 165;
const ACCOUNT_TYPE_TOKEN_ACCOUNT: u8 = 2;
const EXTENSION_HEADER_LENGTH: usize = 4;
/// The extension every account of a token with a transfer hook carries. Its
/// one byte is 1 only while the Token Extensions program is moving tokens out
/// of or into the account.
const TRANSFER_HOOK_ACCOUNT_EXTENSION: u16 = 15;

/// Fail unless `source_token` is a token account of `mint`, owned by `owner`,
/// that the Token Extensions program is transferring from right now.
///
/// Anyone can send this program a transfer hook instruction. Without this
/// check a direct call would be counted as a transfer that never happened.
fn check_is_transferring(
    source_token: &UncheckedAccount,
    mint: &Address,
    owner: &Address,
) -> Result<()> {
    if source_token.owner() != &Token2022::ID {
        return Err(ProgramError::IllegalOwner);
    }
    let data = source_token.data();
    if data.len() <= TOKEN_ACCOUNT_BASE_LENGTH
        || data[TOKEN_ACCOUNT_BASE_LENGTH] != ACCOUNT_TYPE_TOKEN_ACCOUNT
        || &data[..TOKEN_ACCOUNT_MINT_END] != mint.as_ref()
        || &data[TOKEN_ACCOUNT_MINT_END..TOKEN_ACCOUNT_OWNER_END] != owner.as_ref()
    {
        return Err(ProgramError::InvalidAccountData);
    }

    let mut offset = TOKEN_ACCOUNT_BASE_LENGTH + 1;
    while offset + EXTENSION_HEADER_LENGTH <= data.len() {
        let extension_type = u16::from_le_bytes([data[offset], data[offset + 1]]);
        let length = u16::from_le_bytes([data[offset + 2], data[offset + 3]]) as usize;
        let start = offset + EXTENSION_HEADER_LENGTH;
        if start + length > data.len() {
            break;
        }
        if extension_type == TRANSFER_HOOK_ACCOUNT_EXTENSION {
            if length >= 1 && data[start] == 1 {
                return Ok(());
            }
            break;
        }
        offset = start + length;
    }

    Err(TransferError::IsNotCurrentlyTransferring.into())
}
