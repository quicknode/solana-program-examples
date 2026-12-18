#![no_std]

use quasar_lang::{
    cpi::{Cpi, CpiAccount},
    pda::SignerSeeds,
    prelude::*,
    sysvar::RentSource,
    wrapper::ProgramId,
};
use quasar_spl::prelude::Token2022;

declare_id!("AcfQLsYKuzprcCNH1n96pKKgAbAnZchwpbr3gbVN742n");

/// Demonstrates the MintCloseAuthority extension which allows closing mint
/// accounts (normally impossible). Includes close functionality via CPI.
#[program]
mod quasar_mint_close_authority {
    use super::*;

    /// Create a mint with the MintCloseAuthority extension.
    #[instruction(0)]
    pub fn initialize(mut ctx: Ctx<InitializeAccountConstraints>) -> Result<()> {
        handle_initialize(&mut ctx.accounts)
    }

    /// Close the mint account, reclaiming lamports to the authority.
    #[instruction(1)]
    pub fn close(mut ctx: Ctx<CloseAccountConstraints>) -> Result<()> {
        handle_close(&mut ctx.accounts)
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
fn handle_initialize(accounts: &mut InitializeAccountConstraints) -> Result<()> {
    // 165 (base) + 1 (account type) + 4 (TLV header) + 32 (MintCloseAuthority data) = 202 bytes
    let mint_size = 202;

    quasar_lang::system::create(
        &accounts.system_program,
        &accounts.payer,
        &mut accounts.mint_account,
        mint_size,
        &Token2022::ID,
        None::<&SignerSeeds<'_, 0>>,
        &RentSource::new(None),
    )?;

    // InitializeMintCloseAuthority: opcode 25, COption::Some flag (1 byte), close_authority pubkey (32 bytes)
    let mut ext_data = [0u8; 34];
    ext_data[0] = 25; // InitializeMintCloseAuthority
    ext_data[1] = 1; // COption::Some
    ext_data[2..34].copy_from_slice(accounts.payer.address().as_ref());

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
    mint_data[34] = 0; // no freeze authority

    Cpi::new(
        &accounts.token_program,
        [CpiAccount::writable(&mut accounts.mint_account)],
        mint_data,
    )
    .invoke()
}

#[derive(Accounts)]
pub struct CloseAccountConstraints {
    #[account(mut)]
    pub authority: Signer,
    #[account(mut)]
    pub mint_account: UncheckedAccount,
    pub token_program: Program<Token2022>,
}

#[inline(always)]
fn handle_close(accounts: &mut CloseAccountConstraints) -> Result<()> {
    // The authority is both the destination (writable) and the signing
    // owner. `CpiAccount::writable` takes the wrapper by `&mut`, so it
    // cannot sit beside a second, read-only handle to the same account;
    // `CpiAccount::paying` takes it by `&` instead, and passes it writable
    // and signing.
    // SAFETY: closing the mint only changes the destination's lamports,
    // which are read by value and never borrowed; everything a reference
    // can point to stays unchanged, and so do the authority's checks.
    let destination = unsafe { CpiAccount::paying(&accounts.authority) };

    // CloseAccount: opcode 9
    Cpi::new(
        &accounts.token_program,
        [
            CpiAccount::writable(&mut accounts.mint_account),
            destination,
            CpiAccount::readonly(&accounts.authority).signer(),
        ],
        [9u8],
    )
    .invoke()
}
