#![cfg_attr(not(test), no_std)]

use quasar_lang::sysvars::Sysvar;
use quasar_lang::{cpi::Seed, prelude::*};

#[cfg(test)]
mod tests;

declare_id!("1qahDxKHeCLZhbBU2NyMU6vQCQmEUmdeSEBrG5drffK");

/// SPL Transfer Hook Interface discriminators (SHA-256 prefix).
/// Execute: sha256("spl-transfer-hook-interface:execute")[:8]
#[allow(dead_code)]
const EXECUTE_DISCRIMINATOR: [u8; 8] = [105, 37, 101, 197, 75, 251, 102, 26];

/// Transfer hook that counts how many times a token has been transferred.
/// Each token has its own counter, in a PDA seeded by ["counter", mint].
#[program]
mod quasar_transfer_hook_counter {
    use super::*;

    /// Create the ExtraAccountMetaList PDA (with 1 extra account: the counter PDA)
    /// and the counter PDA itself.
    /// Discriminator = sha256("spl-transfer-hook-interface:initialize-extra-account-metas")[:8]
    #[instruction(discriminator = [43, 34, 13, 49, 167, 88, 235, 235])]
    pub fn initialize_extra_account_meta_list(
        ctx: Ctx<InitializeExtraAccountMetaListAccountConstraints>,
    ) -> Result<(), ProgramError> {
        handle_initialize_extra_account_meta_list(&mut ctx.accounts)
    }

    /// Transfer hook handler - increments the counter on each transfer.
    /// Discriminator = sha256("spl-transfer-hook-interface:execute")[:8]
    #[instruction(discriminator = [105, 37, 101, 197, 75, 251, 102, 26])]
    pub fn transfer_hook(
        ctx: Ctx<TransferHookAccountConstraints>,
        _amount: u64,
    ) -> Result<(), ProgramError> {
        handle_transfer_hook(&mut ctx.accounts)
    }
}

// ---------------------------------------------------------------------------
// InitializeExtraAccountMetaList
// ---------------------------------------------------------------------------

#[derive(Accounts)]
pub struct InitializeExtraAccountMetaListAccountConstraints {
    #[account(mut)]
    pub payer: Signer,
    /// ExtraAccountMetaList PDA: ["extra-account-metas", mint]
    #[account(mut)]
    pub extra_account_meta_list: UncheckedAccount,
    pub mint: UncheckedAccount,
    /// Counter PDA: ["counter", mint]. Each token has its own counter.
    #[account(mut)]
    pub counter_account: UncheckedAccount,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
fn handle_initialize_extra_account_meta_list(
    accounts: &mut InitializeExtraAccountMetaListAccountConstraints,
) -> Result<(), ProgramError> {
    // ExtraAccountMetaList with 1 extra account:
    //   [8 bytes: Execute discriminator]
    //   [4 bytes: data length]
    //   [4 bytes: PodSlice count = 1]
    //   [35 bytes: ExtraAccountMeta entry for the counter PDA]
    // Total = 8 + 4 + 4 + 35 = 51 bytes
    let meta_list_size: u64 = 51;
    let lamports = Rent::get()?.try_minimum_balance(meta_list_size as usize)?;

    // Derive ExtraAccountMetaList PDA
    let mint_address = accounts.mint.to_account_view().address();
    let (expected_pda, bump) = quasar_lang::pda::try_find_program_address(
        &[b"extra-account-metas", mint_address.as_ref()],
        &crate::ID,
    )?;

    let meta_list_address = accounts.extra_account_meta_list.to_account_view().address();
    if meta_list_address != &expected_pda {
        return Err(ProgramError::InvalidSeeds);
    }

    // Create ExtraAccountMetaList PDA
    let bump_bytes = [bump];
    let seeds = [
        Seed::from(b"extra-account-metas" as &[u8]),
        Seed::from(mint_address.as_ref()),
        Seed::from(&bump_bytes as &[u8]),
    ];

    accounts
        .system_program
        .create_account(
            &accounts.payer,
            &accounts.extra_account_meta_list,
            lamports,
            meta_list_size,
            &crate::ID,
        )
        .invoke_signed(&seeds)?;

    // Write TLV data with the counter PDA as an extra account
    let view = unsafe {
        &mut *(&mut accounts.extra_account_meta_list as *mut UncheckedAccount as *mut AccountView)
    };
    let mut data = view.try_borrow_mut()?;

    // Execute discriminator (TLV type tag)
    data[0..8].copy_from_slice(&EXECUTE_DISCRIMINATOR);
    // Data length: 4 (count) + 35 (one ExtraAccountMeta) = 39
    data[8..12].copy_from_slice(&39u32.to_le_bytes());
    // PodSlice count: 1 entry
    data[12..16].copy_from_slice(&1u32.to_le_bytes());

    data[16] = 1; // discriminator: PDA from seeds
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
    data[49] = 0; // is_signer = false
    data[50] = 1; // is_writable = true

    // Also create the counter PDA (8 bytes for u64 counter + 8 bytes discriminator)
    let counter_size: u64 = 16;
    let counter_lamports = Rent::get()?.try_minimum_balance(counter_size as usize)?;

    let (counter_pda, counter_bump) = quasar_lang::pda::try_find_program_address(
        &[b"counter", mint_address.as_ref()],
        &crate::ID,
    )?;

    let counter_address = accounts.counter_account.to_account_view().address();
    if counter_address != &counter_pda {
        return Err(ProgramError::InvalidSeeds);
    }

    let counter_bump_bytes = [counter_bump];
    let counter_seeds = [
        Seed::from(b"counter" as &[u8]),
        Seed::from(mint_address.as_ref()),
        Seed::from(&counter_bump_bytes as &[u8]),
    ];

    accounts
        .system_program
        .create_account(
            &accounts.payer,
            &accounts.counter_account,
            counter_lamports,
            counter_size,
            &crate::ID,
        )
        .invoke_signed(&counter_seeds)?;

    log("Extra account meta list and counter initialized");
    Ok(())
}

// ---------------------------------------------------------------------------
// TransferHook: increment the counter on each transfer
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
    /// Counter PDA (extra account resolved by Token Extensions)
    #[account(mut)]
    pub counter_account: UncheckedAccount,
}

#[inline(always)]
fn handle_transfer_hook(accounts: &mut TransferHookAccountConstraints) -> Result<(), ProgramError> {
    // Fail unless the Token Extensions program is running this hook for a
    // transfer out of `source_token`.
    check_is_transferring(
        accounts.source_token.to_account_view(),
        accounts.mint.to_account_view().address(),
        accounts.owner.to_account_view().address(),
    )?;

    // Read the current counter from the account data
    // The counter is this token's `counter` account. The hook writes to it,
    // so any other account of this program passed here, such as a mint's
    // ExtraAccountMetaList, would have its bytes overwritten.
    let mint_address = accounts.mint.to_account_view().address();
    let (counter_pda, _) = quasar_lang::pda::try_find_program_address(
        &[b"counter", mint_address.as_ref()],
        &crate::ID,
    )?;
    let counter_view = accounts.counter_account.to_account_view();
    if counter_view.address() != &counter_pda {
        return Err(ProgramError::InvalidSeeds);
    }
    if !counter_view.owned_by(&crate::ID) {
        return Err(ProgramError::IllegalOwner);
    }

    let view = unsafe {
        &mut *(&mut accounts.counter_account as *mut UncheckedAccount as *mut AccountView)
    };
    let mut data = view.try_borrow_mut()?;

    // Counter is at offset 8 (after 8-byte Anchor-style discriminator)
    // In our case we just use the first 8 bytes as the counter
    if data.len() < 16 {
        return Err(ProgramError::AccountDataTooSmall);
    }

    let mut counter_bytes = [0u8; 8];
    counter_bytes.copy_from_slice(&data[8..16]);
    let counter = u64::from_le_bytes(counter_bytes);

    let new_counter = counter
        .checked_add(1)
        .ok_or(ProgramError::ArithmeticOverflow)?;

    data[8..16].copy_from_slice(&new_counter.to_le_bytes());

    log("Transfer hook: counter incremented");
    Ok(())
}

// ---------------------------------------------------------------------------
// Only the Token Extensions program, during a transfer, may run the hook
// ---------------------------------------------------------------------------

/// Errors with the same codes as the Anchor versions of this program.
#[error_code]
pub enum TransferError {
    /// The source token account is not in the middle of a transfer.
    IsNotCurrentlyTransferring = 6001,
}

/// The Token Extensions program, which owns every token account it runs this
/// hook for.
const TOKEN_EXTENSIONS_PROGRAM_ID: Address =
    address!("TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb");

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
    source_token: &AccountView,
    mint: &Address,
    owner: &Address,
) -> Result<(), ProgramError> {
    if !source_token.owned_by(&TOKEN_EXTENSIONS_PROGRAM_ID) {
        return Err(ProgramError::IllegalOwner);
    }
    let data = source_token.try_borrow()?;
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
