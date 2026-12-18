use quasar_lang::cpi::{Cpi, CpiAccount};
use quasar_lang::pda::Seeds;
use quasar_lang::prelude::*;
use quasar_lang::sysvar::RentSource;
use quasar_spl::prelude::Token2022;
use solana_msg::sol_log;

use crate::constants::*;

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
    let meta_list_size = 51;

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

    // Write ExtraAccountMeta TLV data
    let data = accounts.extra_metas_account.data_mut();

    data[0..8].copy_from_slice(&EXECUTE_DISCRIMINATOR);
    data[8..12].copy_from_slice(&39u32.to_le_bytes());
    data[12..16].copy_from_slice(&1u32.to_le_bytes());

    // ABWallet PDA: seeds = [Literal("ab_wallet"), AccountData(2, 32, 32)]
    data[16] = 1; // PDA from seeds
    let mut config = [0u8; 32];
    config[0] = 2; // 2 seeds
    config[1] = 0; // literal
    config[2] = 9; // length
    config[3..12].copy_from_slice(AB_WALLET_SEED);
    config[12] = 1; // account data
    config[13] = 2; // account_index (destination token account)
    config[14] = 32; // data_index
    config[15] = 32; // length
    data[17..49].copy_from_slice(&config);
    data[49] = 0; // not signer
    data[50] = 0; // not writable

    sol_log("Transfer hook attached to mint");
    Ok(())
}
