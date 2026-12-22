#![no_std]

use quasar_lang::{
    cpi::{Cpi, CpiAccount},
    pda::SignerSeeds,
    prelude::*,
    sysvar::RentSource,
    wrapper::ProgramId,
};
use quasar_spl::prelude::Token2022;

declare_id!("4evptdGtALCNT8uTxJhbWBRZpBE8w5oNtmgfSyfQu7td");

/// A transfer fee: `transfer_fee_basis_points` of each transfer, capped at
/// `maximum_fee` minor units.
#[derive(InstructionData)]
pub struct FeeConfig {
    pub transfer_fee_basis_points: u16,
    pub maximum_fee: u64,
}

/// A transfer of `amount` minor units, and the `fee` the sender expects
/// the mint to withhold from it.
#[derive(InstructionData)]
pub struct TransferArgs {
    pub amount: u64,
    pub fee: u64,
}

/// Demonstrates the TransferFee extension: creating a mint with transfer fees,
/// transferring with fee, updating the fee, and withdrawing withheld fees.
#[program]
mod quasar_transfer_fee {
    use super::*;

    /// Create a mint with the TransferFeeConfig extension.
    #[instruction(0)]
    pub fn initialize(mut ctx: Ctx<InitializeAccountConstraints, FeeConfig>) -> Result<()> {
        let (transfer_fee_basis_points, maximum_fee) =
            (ctx.data.transfer_fee_basis_points, ctx.data.maximum_fee);
        handle_initialize(&mut ctx.accounts, transfer_fee_basis_points, maximum_fee)
    }

    /// Transfer tokens with fee.
    #[instruction(1)]
    pub fn transfer(mut ctx: Ctx<TransferAccountConstraints, TransferArgs>) -> Result<()> {
        let (amount, fee) = (ctx.data.amount, ctx.data.fee);
        handle_transfer(&mut ctx.accounts, amount, fee)
    }

    /// Update the transfer fee (takes effect after 2 epochs).
    #[instruction(2)]
    pub fn update_fee(mut ctx: Ctx<UpdateFeeAccountConstraints, FeeConfig>) -> Result<()> {
        let (transfer_fee_basis_points, maximum_fee) =
            (ctx.data.transfer_fee_basis_points, ctx.data.maximum_fee);
        handle_update_fee(&mut ctx.accounts, transfer_fee_basis_points, maximum_fee)
    }

    /// Withdraw withheld fees from the mint account.
    #[instruction(3)]
    pub fn withdraw(mut ctx: Ctx<WithdrawAccountConstraints>) -> Result<()> {
        handle_withdraw(&mut ctx.accounts)
    }
}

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
fn handle_initialize(
    accounts: &mut InitializeAccountConstraints,
    basis_points: u16,
    max_fee: u64,
) -> Result<()> {
    // 165 (base) + 1 (AccountType) + 4 (TLV header) + 108 (TransferFeeConfig data) = 278 bytes
    let mint_size = 278;

    quasar_lang::system::create(
        &accounts.system_program,
        &accounts.payer,
        &mut accounts.mint_account,
        mint_size,
        &Token2022::ID,
        None::<&SignerSeeds<'_, 0>>,
        &RentSource::new(None),
    )?;

    // TransferFeeExtension opcode 26, sub-instruction 0 = InitializeTransferFeeConfig
    // Data: [26, 0, COption_flag(1), config_authority(32), COption_flag(1), withdraw_authority(32),
    //        basis_points(u16 LE), max_fee(u64 LE)]
    let mut ext_data = [0u8; 78];
    ext_data[0] = 26; // TransferFeeExtension
    ext_data[1] = 0; // InitializeTransferFeeConfig sub-instruction
    ext_data[2] = 1; // COption::Some for config_authority
    ext_data[3..35].copy_from_slice(accounts.payer.address().as_ref());
    ext_data[35] = 1; // COption::Some for withdraw_authority
    ext_data[36..68].copy_from_slice(accounts.payer.address().as_ref());
    ext_data[68..70].copy_from_slice(&basis_points.to_le_bytes());
    ext_data[70..78].copy_from_slice(&max_fee.to_le_bytes());

    Cpi::new(
        &accounts.token_program,
        [CpiAccount::writable(&mut accounts.mint_account)],
        ext_data,
    )
    .invoke()?;

    // InitializeMint2
    let mut mint_data = [0u8; 67];
    mint_data[0] = 20;
    mint_data[1] = 2;
    mint_data[2..34].copy_from_slice(accounts.payer.address().as_ref());
    mint_data[34] = 1;
    mint_data[35..67].copy_from_slice(accounts.payer.address().as_ref());

    Cpi::new(
        &accounts.token_program,
        [CpiAccount::writable(&mut accounts.mint_account)],
        mint_data,
    )
    .invoke()
}

#[derive(Accounts)]
pub struct TransferAccountConstraints {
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
fn handle_transfer(accounts: &mut TransferAccountConstraints, amount: u64, fee: u64) -> Result<()> {
    // TransferCheckedWithFee: opcode 37
    // Data: [37, amount (u64 LE), decimals (u8), fee (u64 LE)]
    let mut data = [0u8; 18];
    data[0] = 37;
    data[1..9].copy_from_slice(&amount.to_le_bytes());
    data[9] = 2; // decimals
    data[10..18].copy_from_slice(&fee.to_le_bytes());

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

#[derive(Accounts)]
pub struct UpdateFeeAccountConstraints {
    pub authority: Signer,
    #[account(mut)]
    pub mint_account: UncheckedAccount,
    pub token_program: Program<Token2022>,
}

#[inline(always)]
fn handle_update_fee(
    accounts: &mut UpdateFeeAccountConstraints,
    basis_points: u16,
    max_fee: u64,
) -> Result<()> {
    // SetTransferFee: opcode 26, sub-opcode 4
    // Actually: extension instruction layout is different.
    // TransferFeeInstruction::SetTransferFee = 4 within type 26
    let mut data = [0u8; 12];
    data[0] = 26;
    data[1] = 4; // SetTransferFee sub-instruction
    data[2..4].copy_from_slice(&basis_points.to_le_bytes());
    data[4..12].copy_from_slice(&max_fee.to_le_bytes());

    Cpi::new(
        &accounts.token_program,
        [
            CpiAccount::writable(&mut accounts.mint_account),
            CpiAccount::readonly(&accounts.authority).signer(),
        ],
        data,
    )
    .invoke()
}

#[derive(Accounts)]
pub struct WithdrawAccountConstraints {
    pub authority: Signer,
    #[account(mut)]
    pub mint_account: UncheckedAccount,
    #[account(mut)]
    pub destination: UncheckedAccount,
    pub token_program: Program<Token2022>,
}

#[inline(always)]
fn handle_withdraw(accounts: &mut WithdrawAccountConstraints) -> Result<()> {
    // WithdrawWithheldTokensFromMint: opcode 26, sub-opcode 3
    let data: [u8; 2] = [26, 3];

    Cpi::new(
        &accounts.token_program,
        [
            CpiAccount::writable(&mut accounts.mint_account),
            CpiAccount::writable(&mut accounts.destination),
            CpiAccount::readonly(&accounts.authority).signer(),
        ],
        data,
    )
    .invoke()
}
