#![no_std]

use quasar_lang::{
    cpi::{Cpi, CpiAccount},
    pda::SignerSeeds,
    prelude::*,
    sysvar::RentSource,
    wrapper::ProgramId,
};
use quasar_spl::prelude::Token2022;

declare_id!("4qR5HFbDMdPxL3fL3d98XiFe6miHQxcCFGzzzR9nx5DM");

/// Creates one mint carrying two extensions: MintCloseAuthority, so the payer
/// can close the mint and reclaim its rent once supply is zero, and
/// NonTransferable, so the tokens it mints can never leave the account they are
/// minted to.
#[program]
mod quasar_multiple_extensions {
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
    // 165 (base) + 1 (account type)
    //   + 4 (TLV header) + 32 (MintCloseAuthority data)
    //   + 4 (TLV header) + 0 (NonTransferable has no data)
    //   = 206 bytes
    let mint_size = 206;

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

    // 2. Initialize MintCloseAuthority extension: opcode 25, COption::Some flag
    //    (1 byte), close authority address (32 bytes)
    let mut close_authority_data = [0u8; 34];
    close_authority_data[0] = 25; // InitializeMintCloseAuthority
    close_authority_data[1] = 1; // COption::Some
    close_authority_data[2..34].copy_from_slice(accounts.payer.address().as_ref());

    Cpi::new(
        &accounts.token_program,
        [CpiAccount::writable(&mut accounts.mint_account)],
        close_authority_data,
    )
    .invoke()?;

    // 3. Initialize NonTransferable extension: opcode 32 (InitializeNonTransferableMint, no data)
    Cpi::new(
        &accounts.token_program,
        [CpiAccount::writable(&mut accounts.mint_account)],
        [32u8],
    )
    .invoke()?;

    // 4. InitializeMint2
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
