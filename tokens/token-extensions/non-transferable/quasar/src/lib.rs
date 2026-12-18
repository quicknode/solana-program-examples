#![no_std]

use quasar_lang::{
    cpi::{Cpi, CpiAccount},
    pda::SignerSeeds,
    prelude::*,
    sysvar::RentSource,
    wrapper::ProgramId,
};
use quasar_spl::prelude::Token2022;

declare_id!("8Bz4wpHaUckiC169Rg5ZfaBHFemp5S8RwTSDTKzhJ9W");

/// Creates a non-transferable mint (soulbound token). The NonTransferable
/// extension prevents any transfer of tokens minted from this mint.
#[program]
mod quasar_non_transferable {
    use super::*;

    #[instruction(0)]
    pub fn initialize(mut ctx: Ctx<InitializeAccountConstraints>) -> Result<()> {
        handle_initialize(&mut ctx.accounts)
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
    // Mint + NonTransferable extension = 170 bytes
    let mint_size = 170;

    // 1. Create the account, rent exempt and owned by Token-2022.
    quasar_lang::system::create(
        &accounts.system_program,
        &accounts.payer,
        &mut accounts.mint_account,
        mint_size,
        &Token2022::ID,
        None::<&SignerSeeds<'_, 0>>,
        &RentSource::new(None),
    )?;

    // 2. Initialize NonTransferable extension: opcode 32 (InitializeNonTransferableMint, no data)
    Cpi::new(
        &accounts.token_program,
        [CpiAccount::writable(&mut accounts.mint_account)],
        [32u8],
    )
    .invoke()?;

    // 3. InitializeMint2
    let mut mint_data = [0u8; 67];
    mint_data[0] = 20;
    mint_data[1] = 2; // decimals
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
