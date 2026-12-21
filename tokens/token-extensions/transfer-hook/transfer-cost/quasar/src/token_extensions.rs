//! Reads the extensions of Token Extensions Program accounts.
//!
//! A mint or token account with extensions holds its base fields in the
//! first 165 bytes (a mint is padded to that length), then one byte that
//! says which of the two it is, then the extensions. Each extension is a
//! 2-byte type, a 2-byte length and its data.

use {crate::errors::TransferError, quasar_lang::prelude::*};

const BASE_LENGTH: usize = 165;
const EXTENSION_HEADER_LENGTH: usize = 4;

/// `ExtensionType::TransferHook`, on a mint: the address that may change the
/// hook, then the address of the hook program.
const TRANSFER_HOOK_EXTENSION: u16 = 14;
const HOOK_PROGRAM_ADDRESS_START: usize = 32;
const HOOK_PROGRAM_ADDRESS_END: usize = 64;

/// `ExtensionType::TransferHookAccount`, on every token account of a mint
/// that has a transfer hook. Its one byte is 1 only while the Token
/// Extensions Program is moving tokens out of or into the account.
const TRANSFER_HOOK_ACCOUNT_EXTENSION: u16 = 15;

/// The data of the extension of type `wanted_type` in `account_data`.
fn find_extension(account_data: &[u8], wanted_type: u16) -> Option<&[u8]> {
    let mut extensions = account_data.get(BASE_LENGTH.checked_add(1)?..)?;
    while extensions.len() >= EXTENSION_HEADER_LENGTH {
        let (header, after_header) = extensions.split_at(EXTENSION_HEADER_LENGTH);
        let extension_type = u16::from_le_bytes([header[0], header[1]]);
        let length = u16::from_le_bytes([header[2], header[3]]) as usize;
        if after_header.len() < length {
            return None;
        }
        let (extension_data, after_extension) = after_header.split_at(length);
        if extension_type == wanted_type {
            return Some(extension_data);
        }
        extensions = after_extension;
    }
    None
}

/// Fail unless the Token Extensions Program is moving tokens out of or into
/// `token_account` right now.
///
/// Anyone can send this program a transfer hook instruction. Without this
/// check a direct call would charge the owner for a transfer that never
/// happened.
pub fn check_is_transferring(token_account: &AccountView) -> Result<(), ProgramError> {
    let account_data = token_account.try_borrow()?;
    let is_transferring = find_extension(&account_data, TRANSFER_HOOK_ACCOUNT_EXTENSION)
        .and_then(|extension_data| extension_data.first())
        .is_some_and(|flag| *flag == 1);
    require!(is_transferring, TransferError::IsNotCurrentlyTransferring);
    Ok(())
}

/// Fail unless the transfer hook of `mint` is this program.
///
/// The transferring flag on a token account says the Token Extensions
/// Program is calling a transfer hook, but not which one. The mint names its
/// hook program, so when that is this program the flag was set for a call
/// into this hook, with accounts the Token Extensions Program chose. Without
/// this check, the hook program of any other mint could call this one while
/// its own transfer is running and charge a wallet that never sent this
/// token.
pub fn check_mint_uses_this_hook(mint: &AccountView) -> Result<(), ProgramError> {
    let account_data = mint.try_borrow()?;
    let uses_this_hook = find_extension(&account_data, TRANSFER_HOOK_EXTENSION)
        .and_then(|extension_data| {
            extension_data.get(HOOK_PROGRAM_ADDRESS_START..HOOK_PROGRAM_ADDRESS_END)
        })
        .is_some_and(|hook_program| hook_program == crate::ID.as_ref());
    require!(uses_this_hook, TransferError::MintDoesNotUseThisHook);
    Ok(())
}
