#![no_std]

use quasar_lang::{
    cpi::{Cpi, CpiAccount},
    prelude::*,
};
use quasar_spl::prelude::Token2022;

declare_id!("6tU3MEowU6oxxeDZLSxEwzcEZsZrhBJsfUR6xECvShid");

/// CPI Guard prevents delegated transfers via CPI. This program demonstrates
/// that a CPI transfer_checked call will fail when the sender's token account
/// has the CPI Guard extension enabled.
#[program]
mod quasar_cpi_guard {
    use super::*;

    /// Attempt a CPI transfer_checked. Will fail if CPI Guard is enabled
    /// on the sender's token account.
    #[instruction(0)]
    pub fn cpi_transfer(mut ctx: Ctx<CpiTransferAccountConstraints>) -> Result<()> {
        handle_cpi_transfer(&mut ctx.accounts)
    }
}

#[derive(Accounts)]
pub struct CpiTransferAccountConstraints {
    #[account(mut)]
    pub sender: Signer,
    #[account(mut)]
    pub sender_token_account: UncheckedAccount,
    pub mint_account: UncheckedAccount,
    #[account(mut)]
    pub recipient_token_account: UncheckedAccount,
    pub token_program: Program<Token2022>,
}

#[inline(always)]
fn handle_cpi_transfer(accounts: &mut CpiTransferAccountConstraints) -> Result<()> {
    // TransferChecked: opcode 12, amount=1, decimals=9
    let mut data = [0u8; 10];
    data[0] = 12;
    data[1..9].copy_from_slice(&1u64.to_le_bytes());
    data[9] = 9; // decimals

    Cpi::new(
        &accounts.token_program,
        [
            CpiAccount::writable(&mut accounts.sender_token_account),
            CpiAccount::readonly(&accounts.mint_account),
            CpiAccount::writable(&mut accounts.recipient_token_account),
            CpiAccount::readonly(&accounts.sender).signer(),
        ],
        data,
    )
    .invoke()
}
