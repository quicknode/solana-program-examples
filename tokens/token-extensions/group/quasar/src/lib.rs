#![no_std]

use quasar_lang::{
    cpi::{Cpi, CpiAccount},
    pda::SignerSeeds,
    prelude::*,
    sysvar::RentSource,
    wrapper::ProgramId,
};
use quasar_spl::prelude::Token2022;

declare_id!("4XCDGMD8fsdjUzmYj6d9if8twFt1f23Ym52iDmWK8fFs");

/// Creates a mint with the GroupPointer extension.
///
/// The Token Group and Token Member extensions are not yet fully enabled on
/// the Token Extensions program. This example demonstrates initializing the
/// GroupPointer extension on a mint. Actual group/member initialization
/// is commented out in the Anchor version as well.
#[program]
mod quasar_group {
    use super::*;

    #[instruction(0)]
    pub fn initialize_group(mut ctx: Ctx<InitializeGroupAccountConstraints>) -> Result<()> {
        handle_initialize_group(&mut ctx.accounts)
    }
}

#[derive(Accounts)]
pub struct InitializeGroupAccountConstraints {
    #[account(mut)]
    pub payer: Signer,
    #[account(mut)]
    pub mint_account: Signer,
    pub token_program: Program<Token2022>,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
fn handle_initialize_group(accounts: &mut InitializeGroupAccountConstraints) -> Result<()> {
    // Mint + GroupPointer extension = 234 bytes
    // (base mint padded to 165 + account_type byte + GroupPointer TLV [2 type + 2 len + 64 data])
    let mint_size = 234;

    quasar_lang::system::create(
        &accounts.system_program,
        &accounts.payer,
        &mut accounts.mint_account,
        mint_size,
        &Token2022::ID,
        None::<&SignerSeeds<'_, 0>>,
        &RentSource::new(None),
    )?;

    // InitializeGroupPointer: opcode 40, sub-opcode 0
    // (opcode 41 is GroupMemberPointer, not GroupPointer)
    // Data: [40, 0, authority (32 bytes), group_address (32 bytes)]
    let mut ext_data = [0u8; 66];
    ext_data[0] = 40;
    ext_data[1] = 0;
    // authority = mint itself (self-referential PDA pattern)
    ext_data[2..34].copy_from_slice(accounts.mint_account.address().as_ref());
    // group_address = mint itself
    ext_data[34..66].copy_from_slice(accounts.mint_account.address().as_ref());

    Cpi::new(
        &accounts.token_program,
        [CpiAccount::writable(&mut accounts.mint_account)],
        ext_data,
    )
    .invoke()?;

    // InitializeMint2: mint authority = mint itself (for self-signing)
    let mut mint_data = [0u8; 67];
    mint_data[0] = 20;
    mint_data[1] = 2;
    mint_data[2..34].copy_from_slice(accounts.mint_account.address().as_ref());
    mint_data[34] = 1;
    mint_data[35..67].copy_from_slice(accounts.mint_account.address().as_ref());

    Cpi::new(
        &accounts.token_program,
        [CpiAccount::writable(&mut accounts.mint_account)],
        mint_data,
    )
    .invoke()
}
