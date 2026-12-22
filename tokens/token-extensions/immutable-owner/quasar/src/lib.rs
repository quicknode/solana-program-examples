#![no_std]

use quasar_lang::{
    cpi::{Cpi, CpiAccount},
    pda::SignerSeeds,
    prelude::*,
    sysvar::RentSource,
    wrapper::ProgramId,
};
use quasar_spl::prelude::Token2022;

declare_id!("6g5URpqqurW8RbKjuGeRCVZBKky3J4kYcLeotQ6vj6UT");

/// Creates a token account with the ImmutableOwner extension, which prevents
/// the owner of the token account from being reassigned.
#[program]
mod quasar_immutable_owner {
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
    pub token_account: Signer,
    pub mint_account: UncheckedAccount,
    pub token_program: Program<Token2022>,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
fn handle_initialize(accounts: &mut InitializeAccountConstraints) -> Result<()> {
    // 165 (base) + 1 (account type) + 4 (TLV header, ImmutableOwner is zero-size) = 170 bytes
    let account_size = 170;

    // 1. Create the account, rent exempt and owned by Token-2022.
    quasar_lang::system::create(
        &accounts.system_program,
        &accounts.payer,
        &mut accounts.token_account,
        account_size,
        &Token2022::ID,
        None::<&SignerSeeds<'_, 0>>,
        &RentSource::new(None),
    )?;

    // 2. Initialize ImmutableOwner extension: opcode 22 (no additional data)
    Cpi::new(
        &accounts.token_program,
        [CpiAccount::writable(&mut accounts.token_account)],
        [22u8],
    )
    .invoke()?;

    // 3. InitializeAccount3: opcode 18, owner pubkey
    let mut data = [0u8; 33];
    data[0] = 18;
    data[1..33].copy_from_slice(accounts.payer.address().as_ref());

    Cpi::new(
        &accounts.token_program,
        [
            CpiAccount::writable(&mut accounts.token_account),
            CpiAccount::readonly(&accounts.mint_account),
        ],
        data,
    )
    .invoke()
}
