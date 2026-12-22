#![no_std]

use quasar_lang::{
    cpi::{Cpi, CpiAccount},
    pda::SignerSeeds,
    prelude::*,
    sysvar::RentSource,
    wrapper::ProgramId,
};
use quasar_spl::prelude::Token2022;

declare_id!("A9rxKS84ZoJVyeTfQbCEfxME2vvAM4uwSMjkmhR5XWb1");

/// Creates a mint with the PermanentDelegate extension - a delegate that
/// can transfer or burn any tokens from any account of this mint.
#[program]
mod quasar_permanent_delegate {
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
    // 165 (base) + 1 (account type) + 4 (TLV header) + 32 (PermanentDelegate data) = 202 bytes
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

    // InitializePermanentDelegate: opcode 35, delegate pubkey (32 bytes, not COption)
    let mut ext_data = [0u8; 33];
    ext_data[0] = 35;
    ext_data[1..33].copy_from_slice(accounts.payer.address().as_ref());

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
