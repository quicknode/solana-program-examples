#![cfg_attr(not(test), no_std)]

use quasar_lang::sysvars::Sysvar;
use quasar_lang::{
    cpi::{CpiCall, InstructionAccount},
    prelude::*,
};

#[cfg(test)]
mod tests;

declare_id!("4qR5HFbDMdPxL3fL3d98XiFe6miHQxcCFGzzzR9nx5DM");

pub struct Token2022Program;
impl Id for Token2022Program {
    const ID: Address = Address::new_from_array([
        6, 221, 246, 225, 238, 117, 143, 222, 24, 66, 93, 188, 228, 108, 205, 218, 182, 26, 252,
        77, 131, 185, 13, 39, 254, 189, 249, 40, 216, 161, 139, 252,
    ]);
}

/// Creates one mint carrying two extensions: MintCloseAuthority, so the payer
/// can close the mint and reclaim its rent once supply is zero, and
/// NonTransferable, so the tokens it mints can never leave the account they are
/// minted to.
#[program]
mod quasar_multiple_extensions {
    use super::*;

    #[instruction(discriminator = 0)]
    pub fn initialize(ctx: Ctx<InitializeAccountConstraints>) -> Result<(), ProgramError> {
        handle_initialize(&mut ctx.accounts)
    }
}

#[derive(Accounts)]
pub struct InitializeAccountConstraints {
    #[account(mut)]
    pub payer: Signer,
    #[account(mut)]
    pub mint_account: Signer,
    pub token_program: Program<Token2022Program>,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
fn handle_initialize(accounts: &mut InitializeAccountConstraints) -> Result<(), ProgramError> {
    // 165 (base) + 1 (account type)
    //   + 4 (TLV header) + 32 (MintCloseAuthority data)
    //   + 4 (TLV header) + 0 (NonTransferable has no data)
    //   = 206 bytes
    let mint_size: u64 = 206;
    let lamports = Rent::get()?.try_minimum_balance(mint_size as usize)?;

    // 1. Create account
    accounts
        .system_program
        .create_account(
            &accounts.payer,
            &accounts.mint_account,
            lamports,
            mint_size,
            accounts.token_program.to_account_view().address(),
        )
        .invoke()?;

    // 2. Initialize MintCloseAuthority extension: opcode 25, COption::Some flag
    //    (1 byte), close authority address (32 bytes)
    let mut close_authority_data = [0u8; 34];
    close_authority_data[0] = 25; // InitializeMintCloseAuthority
    close_authority_data[1] = 1; // COption::Some
    close_authority_data[2..34]
        .copy_from_slice(accounts.payer.to_account_view().address().as_ref());

    CpiCall::new(
        accounts.token_program.to_account_view().address(),
        [InstructionAccount::writable(
            accounts.mint_account.to_account_view().address(),
        )],
        [accounts.mint_account.to_account_view()],
        close_authority_data,
    )
    .invoke()?;

    // 3. Initialize NonTransferable extension: opcode 32 (InitializeNonTransferableMint, no data)
    CpiCall::new(
        accounts.token_program.to_account_view().address(),
        [InstructionAccount::writable(
            accounts.mint_account.to_account_view().address(),
        )],
        [accounts.mint_account.to_account_view()],
        [32u8],
    )
    .invoke()?;

    // 4. InitializeMint2
    let mut mint_data = [0u8; 67];
    mint_data[0] = 20;
    mint_data[1] = 2; // decimals
    mint_data[2..34].copy_from_slice(accounts.payer.to_account_view().address().as_ref());
    mint_data[34] = 1; // has freeze authority
    mint_data[35..67].copy_from_slice(accounts.payer.to_account_view().address().as_ref());

    CpiCall::new(
        accounts.token_program.to_account_view().address(),
        [InstructionAccount::writable(
            accounts.mint_account.to_account_view().address(),
        )],
        [accounts.mint_account.to_account_view()],
        mint_data,
    )
    .invoke()
}
