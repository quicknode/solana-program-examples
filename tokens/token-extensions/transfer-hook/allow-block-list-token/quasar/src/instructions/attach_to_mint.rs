use quasar_lang::cpi::{Cpi, CpiAccount};
use quasar_lang::pda::Seeds;
use quasar_lang::prelude::*;
use quasar_lang::sysvar::RentSource;
use quasar_spl::prelude::Token2022;
use solana_msg::sol_log;

use crate::constants::*;
use crate::instructions::init_mint::{EXTRA_METAS_SIZE, write_ab_wallet_extra_metas};

#[derive(Accounts)]
pub struct AttachToMintAccountConstraints {
    #[account(mut)]
    pub payer: Signer,
    #[account(mut)]
    pub mint: UncheckedAccount,
    #[account(mut)]
    pub extra_metas_account: UncheckedAccount,
    pub system_program: Program<SystemProgram>,
    pub token_program: Program<Token2022>,
}

#[inline(always)]
pub fn handle_attach_to_mint(accounts: &mut AttachToMintAccountConstraints) -> Result<()> {
    let mint_key = *accounts.mint.address();

    // TransferHookUpdate: opcode 36, sub-opcode 1
    // Sets the transfer hook program_id on the mint. The optional program_id
    // is a COption: 4 bytes (0 = None, 1 = Some), then 32 bytes if Some.
    // Total ix data = 2 (opcode + sub) + 4 + 32 = 38
    let mut update_data = [0u8; 38];
    update_data[0] = 36; // TransferHookExtension opcode
    update_data[1] = 1; // Update sub-instruction
    update_data[2..6].copy_from_slice(&1u32.to_le_bytes()); // COption::Some
    update_data[6..38].copy_from_slice(crate::ID.as_ref());

    Cpi::new(
        &accounts.token_program,
        [
            CpiAccount::writable(&mut accounts.mint),
            CpiAccount::readonly(&accounts.payer).signer(),
        ],
        update_data,
    )
    .invoke()?;

    // Initialize the ExtraAccountMetaList PDA (same as in init_mint).
    let meta_list_size = EXTRA_METAS_SIZE;

    let (expected_pda, bump) =
        Seeds::new([META_LIST_ACCOUNT_SEED, mint_key.as_ref()]).canonical(&crate::ID)?;
    if accounts.extra_metas_account.address() != &expected_pda {
        return Err(ProgramError::InvalidSeeds);
    }

    let signer = Seeds::new([META_LIST_ACCOUNT_SEED, mint_key.as_ref()]).with_bump(bump);
    quasar_lang::system::create(
        &accounts.system_program,
        &accounts.payer,
        &mut accounts.extra_metas_account,
        meta_list_size,
        &crate::ID,
        Some(&signer),
        &RentSource::new(None),
    )?;

    // Write the list: one extra account, the recipient's ABWallet.
    write_ab_wallet_extra_metas(accounts.extra_metas_account.data_mut());

    sol_log("Transfer hook attached to mint");
    Ok(())
}
