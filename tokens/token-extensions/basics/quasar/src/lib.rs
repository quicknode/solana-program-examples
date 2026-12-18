#![no_std]

use quasar_lang::{
    cpi::{Cpi, CpiAccount},
    prelude::*,
};
use quasar_spl::prelude::Token2022;

declare_id!("6qNqxkRF791FXFeQwqYQLEzAbGiqDULC5SSHVsfRoG89");

/// How many minor units (the raw integer the token program operates on) to
/// mint or transfer.
#[derive(InstructionData)]
pub struct Amount {
    pub amount: u64,
}

/// Demonstrates Token Extensions basics: minting tokens and transferring (checked)
/// via raw CPI to the Token Extensions program.
#[program]
mod quasar_token_2022_basics {
    use super::*;

    /// Mint tokens to a recipient's token account.
    #[instruction(0)]
    pub fn mint_token(mut ctx: Ctx<MintTokenAccountConstraints, Amount>) -> Result<()> {
        let amount = ctx.data.amount;
        handle_mint_token(&mut ctx.accounts, amount)
    }

    /// Transfer tokens using transfer_checked (required for Token Extensions).
    #[instruction(1)]
    pub fn transfer_token(mut ctx: Ctx<TransferTokenAccountConstraints, Amount>) -> Result<()> {
        let amount = ctx.data.amount;
        handle_transfer_token(&mut ctx.accounts, amount)
    }
}

/// Accounts for minting tokens via Token Extensions.
#[derive(Accounts)]
pub struct MintTokenAccountConstraints {
    #[account(mut)]
    pub authority: Signer,
    #[account(mut)]
    pub mint: UncheckedAccount,
    #[account(mut)]
    pub receiver: UncheckedAccount,
    pub token_program: Program<Token2022>,
}

#[inline(always)]
fn handle_mint_token(accounts: &mut MintTokenAccountConstraints, amount: u64) -> Result<()> {
    // SPL Token MintTo instruction: opcode 7, amount as u64 LE.
    let data = build_u64_data(7, amount);
    Cpi::new(
        &accounts.token_program,
        [
            CpiAccount::writable(&mut accounts.mint),
            CpiAccount::writable(&mut accounts.receiver),
            CpiAccount::readonly(&accounts.authority).signer(),
        ],
        data,
    )
    .invoke()
}

/// Accounts for transferring tokens via Token Extensions transfer_checked.
#[derive(Accounts)]
pub struct TransferTokenAccountConstraints {
    #[account(mut)]
    pub sender: Signer,
    #[account(mut)]
    pub from: UncheckedAccount,
    pub mint: UncheckedAccount,
    #[account(mut)]
    pub to: UncheckedAccount,
    pub token_program: Program<Token2022>,
}

#[inline(always)]
fn handle_transfer_token(
    accounts: &mut TransferTokenAccountConstraints,
    amount: u64,
) -> Result<()> {
    // SPL Token TransferChecked instruction: opcode 12, amount as u64 LE, decimals as u8.
    let data = build_transfer_checked_data(amount, 6);
    Cpi::new(
        &accounts.token_program,
        [
            CpiAccount::writable(&mut accounts.from),
            CpiAccount::readonly(&accounts.mint),
            CpiAccount::writable(&mut accounts.to),
            CpiAccount::readonly(&accounts.sender).signer(),
        ],
        data,
    )
    .invoke()
}

/// Build a 9-byte instruction data: [opcode, u64 LE amount].
#[inline(always)]
fn build_u64_data(opcode: u8, amount: u64) -> [u8; 9] {
    let mut data = [0u8; 9];
    data[0] = opcode;
    data[1..9].copy_from_slice(&amount.to_le_bytes());
    data
}

/// Build TransferChecked data: [12, u64 LE amount, u8 decimals].
#[inline(always)]
fn build_transfer_checked_data(amount: u64, decimals: u8) -> [u8; 10] {
    let mut data = [0u8; 10];
    data[0] = 12;
    data[1..9].copy_from_slice(&amount.to_le_bytes());
    data[9] = decimals;
    data
}
