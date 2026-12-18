#![no_std]

use quasar_lang::{
    cpi::{Cpi, CpiAccount},
    pda::SignerSeeds,
    prelude::*,
    sysvar::RentSource,
    wrapper::ProgramId,
};
use quasar_spl::prelude::Token2022;

declare_id!("5BQyC7y2Pc283woThq11uZRqsgcRbBRLKz4yQ8BJadi2");

/// Creates a token account with the MemoTransfer extension (requires memos
/// on incoming transfers) and allows disabling it.
#[program]
mod quasar_memo_transfer {
    use super::*;

    #[instruction(0)]
    pub fn initialize(mut ctx: Ctx<InitializeAccountConstraints>) -> Result<()> {
        handle_initialize(&mut ctx.accounts)
    }

    #[instruction(1)]
    pub fn disable(mut ctx: Ctx<DisableAccountConstraints>) -> Result<()> {
        handle_disable(&mut ctx.accounts)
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
    // Token account + MemoTransfer extension = 300 bytes
    let account_size = 300;

    quasar_lang::system::create(
        &accounts.system_program,
        &accounts.payer,
        &mut accounts.token_account,
        account_size,
        &Token2022::ID,
        None::<&SignerSeeds<'_, 0>>,
        &RentSource::new(None),
    )?;

    // InitializeAccount3: opcode 18, owner pubkey
    let mut init_data = [0u8; 33];
    init_data[0] = 18;
    init_data[1..33].copy_from_slice(accounts.payer.address().as_ref());

    Cpi::new(
        &accounts.token_program,
        [
            CpiAccount::writable(&mut accounts.token_account),
            CpiAccount::readonly(&accounts.mint_account),
        ],
        init_data,
    )
    .invoke()?;

    // MemoTransfer enable: opcode 30, sub-opcode 0
    Cpi::new(
        &accounts.token_program,
        [
            CpiAccount::writable(&mut accounts.token_account),
            CpiAccount::readonly(&accounts.payer).signer(),
        ],
        [30u8, 0],
    )
    .invoke()
}

#[derive(Accounts)]
pub struct DisableAccountConstraints {
    #[account(mut)]
    pub owner: Signer,
    #[account(mut)]
    pub token_account: UncheckedAccount,
    pub token_program: Program<Token2022>,
}

#[inline(always)]
fn handle_disable(accounts: &mut DisableAccountConstraints) -> Result<()> {
    // MemoTransfer disable: opcode 30, sub-opcode 1
    Cpi::new(
        &accounts.token_program,
        [
            CpiAccount::writable(&mut accounts.token_account),
            CpiAccount::readonly(&accounts.owner).signer(),
        ],
        [30u8, 1],
    )
    .invoke()
}
