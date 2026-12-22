use quasar_lang::cpi::{CpiCall, InstructionAccount, Seed};
use quasar_lang::prelude::*;
use quasar_lang::sysvars::Sysvar;

use crate::constants::*;
use crate::instructions::init_mint::{write_ab_wallet_extra_metas, Token2022, EXTRA_METAS_SIZE};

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
pub fn handle_attach_to_mint(
    accounts: &mut AttachToMintAccountConstraints,
) -> Result<(), ProgramError> {
    let mint_key = accounts.mint.to_account_view().address();
    let payer_key = accounts.payer.to_account_view().address();
    let token_prog = accounts.token_program.to_account_view().address();

    // TransferHookUpdate: opcode 36, sub-opcode 1
    // Sets the transfer hook program_id on the mint.
    let mut update_data = [0u8; 37];
    update_data[0] = 36;
    update_data[1] = 1; // Update sub-instruction
                        // COption<Pubkey>: 4 bytes discriminator (1 = Some) + 32 bytes pubkey
    update_data[2..6].copy_from_slice(&1u32.to_le_bytes()); // Some
    update_data[6..38 - 1].copy_from_slice(&crate::ID.as_ref()[..31]);
    // Actually, COption encoding is: [1u8 if Some, 0 if None] but SPL uses 4 bytes
    // Let me use the right encoding: just 1 byte bool then 32 byte address? No.
    // SPL token uses: 1 byte discriminator (1=Some) followed by 32 bytes.
    // But wait - the TransferHookUpdate instruction encoding for the optional program_id is:
    //   COption: 4 bytes (0 = None, 1 = Some), then 32 bytes if Some.
    // Total ix data = 2 (opcode + sub) + 4 + 32 = 38
    // Let me redo this properly.
    let mut update_data = [0u8; 38];
    update_data[0] = 36; // TransferHookExtension opcode
    update_data[1] = 1; // Update sub-instruction
    update_data[2..6].copy_from_slice(&1u32.to_le_bytes()); // COption::Some
    update_data[6..38].copy_from_slice(crate::ID.as_ref());

    CpiCall::new(
        token_prog,
        [
            InstructionAccount::writable(mint_key),
            InstructionAccount::readonly_signer(payer_key),
        ],
        [
            accounts.mint.to_account_view(),
            accounts.payer.to_account_view(),
        ],
        update_data,
    )
    .invoke()?;

    // Initialize the ExtraAccountMetaList PDA (same as in init_mint).
    let meta_list_size = EXTRA_METAS_SIZE as u64;
    let lamports = Rent::get()?.try_minimum_balance(meta_list_size as usize)?;

    let (expected_pda, bump) = quasar_lang::pda::try_find_program_address(
        &[META_LIST_ACCOUNT_SEED, mint_key.as_ref()],
        &crate::ID,
    )?;
    if accounts.extra_metas_account.to_account_view().address() != &expected_pda {
        return Err(ProgramError::InvalidSeeds);
    }

    let bump_bytes = [bump];
    let seeds = [
        Seed::from(META_LIST_ACCOUNT_SEED),
        Seed::from(mint_key.as_ref()),
        Seed::from(&bump_bytes as &[u8]),
    ];

    accounts
        .system_program
        .create_account(
            &accounts.payer,
            &accounts.extra_metas_account,
            lamports,
            meta_list_size,
            &crate::ID,
        )
        .invoke_signed(&seeds)?;

    // Write the list: one extra account, the recipient's ABWallet.
    let view = unsafe {
        &mut *(&mut accounts.extra_metas_account as *mut UncheckedAccount as *mut AccountView)
    };
    let mut data = view.try_borrow_mut()?;
    write_ab_wallet_extra_metas(&mut data);

    log("Transfer hook attached to mint");
    Ok(())
}
