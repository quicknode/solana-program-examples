#![no_std]

use quasar_lang::{
    cpi::{Cpi, CpiAccount},
    pda::SignerSeeds,
    prelude::*,
    sysvar::RentSource,
    wrapper::ProgramId,
};
use quasar_spl::prelude::Token2022;

declare_id!("DMQdkzRJz8uQSN8Kx2QYmQJn6xLKhsu3LcPYxs314MgC");

/// The interest rate, in basis points.
#[derive(InstructionData)]
pub struct Rate {
    pub rate: i16,
}

/// Creates a mint with the InterestBearingConfig extension and allows
/// updating the interest rate.
#[program]
mod quasar_interest_bearing {
    use super::*;

    #[instruction(0)]
    pub fn initialize(mut ctx: Ctx<InitializeAccountConstraints, Rate>) -> Result<()> {
        let rate = ctx.data.rate;
        handle_initialize(&mut ctx.accounts, rate)
    }

    #[instruction(1)]
    pub fn update_rate(mut ctx: Ctx<UpdateRateAccountConstraints, Rate>) -> Result<()> {
        let rate = ctx.data.rate;
        handle_update_rate(&mut ctx.accounts, rate)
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
fn handle_initialize(accounts: &mut InitializeAccountConstraints, rate: i16) -> Result<()> {
    // 165 (base) + 1 (account type) + 4 (TLV header) + 52 (InterestBearingConfig data) = 222 bytes
    let mint_size = 222;

    quasar_lang::system::create(
        &accounts.system_program,
        &accounts.payer,
        &mut accounts.mint_account,
        mint_size,
        &Token2022::ID,
        None::<&SignerSeeds<'_, 0>>,
        &RentSource::new(None),
    )?;

    // InterestBearingMintInitialize: opcode 33, sub-opcode 0
    // Data: [33, 0, rate_authority (32 bytes), rate (i16 LE)]
    let mut ext_data = [0u8; 36];
    ext_data[0] = 33;
    ext_data[1] = 0; // Initialize sub-opcode
    ext_data[2..34].copy_from_slice(accounts.payer.address().as_ref());
    ext_data[34..36].copy_from_slice(&rate.to_le_bytes());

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
pub struct UpdateRateAccountConstraints {
    #[account(mut)]
    pub authority: Signer,
    #[account(mut)]
    pub mint_account: UncheckedAccount,
    pub token_program: Program<Token2022>,
}

#[inline(always)]
fn handle_update_rate(accounts: &mut UpdateRateAccountConstraints, rate: i16) -> Result<()> {
    // InterestBearingMintUpdateRate: opcode 33, sub-opcode 1, rate (i16 LE)
    let mut data = [0u8; 4];
    data[0] = 33;
    data[1] = 1;
    data[2..4].copy_from_slice(&rate.to_le_bytes());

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
