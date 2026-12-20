//! Refuses tokens that charge a transfer fee.
//!
//! A token made with the Token Extensions Program can carry the transfer fee
//! extension. The token program then keeps part of every transfer, so the
//! receiving account gets less than the amount sent. This program records
//! the amount sent, so with such a token its records would say it holds more
//! than its token accounts do, and the last users to withdraw could not be
//! paid. The check runs once, when a token is first registered, and refuses
//! any token that has the extension, whatever fee it is set to today: the
//! token's fee authority could raise it later.

use anchor_lang::prelude::*;

use crate::errors::OptionsError;

/// The Token Extensions Program. Tokens made with the Classic Token Program
/// have no extensions.
const TOKEN_EXTENSIONS_PROGRAM_ID: Pubkey =
    anchor_lang::pubkey!("TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb");

/// Where a token's extensions start. The token's base data is padded to the
/// length of a token account (165 bytes), one byte says what kind of account
/// this is, and the extensions follow.
const EXTENSIONS_OFFSET: usize = 166;

/// Each extension is a 2-byte type, a 2-byte length, then that many bytes.
const EXTENSION_HEADER_LENGTH: usize = 4;
const UNINITIALIZED_EXTENSION: u16 = 0;
const TRANSFER_FEE_CONFIG_EXTENSION: u16 = 1;

/// Fails with `TransferFeeNotSupported` if `mint` has the transfer fee
/// extension.
pub fn require_no_transfer_fee(mint: &AccountInfo) -> Result<()> {
    if mint.owner != &TOKEN_EXTENSIONS_PROGRAM_ID {
        return Ok(());
    }
    let data = mint.try_borrow_data()?;
    let mut offset = EXTENSIONS_OFFSET;
    while offset + EXTENSION_HEADER_LENGTH <= data.len() {
        let extension_type = u16::from_le_bytes([data[offset], data[offset + 1]]);
        let extension_length = u16::from_le_bytes([data[offset + 2], data[offset + 3]]) as usize;
        if extension_type == UNINITIALIZED_EXTENSION {
            break;
        }
        require!(
            extension_type != TRANSFER_FEE_CONFIG_EXTENSION,
            OptionsError::TransferFeeNotSupported
        );
        offset += EXTENSION_HEADER_LENGTH + extension_length;
    }
    Ok(())
}
