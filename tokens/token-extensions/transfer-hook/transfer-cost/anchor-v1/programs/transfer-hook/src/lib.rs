use anchor_lang::{prelude::*, solana_program::pubkey::Pubkey};
use anchor_spl::{
    associated_token::AssociatedToken,
    token::Token,
    token_2022::spl_token_2022::{
        extension::{
            transfer_hook::{TransferHook, TransferHookAccount},
            BaseStateWithExtensions, BaseStateWithExtensionsMut, PodStateWithExtensions,
            PodStateWithExtensionsMut,
        },
        pod::{PodAccount, PodMint},
    },
    token_interface::Mint,
};
use spl_discriminator::SplDiscriminate;
use spl_tlv_account_resolution::{
    account::ExtraAccountMeta, seeds::Seed, state::ExtraAccountMetaList,
};
use spl_transfer_hook_interface::instruction::{
    ExecuteInstruction, InitializeExtraAccountMetaListInstruction,
};
use std::cell::RefMut;

// transfer-hook program that charges a SOL fee on token transfer
// use a delegate and wrapped SOL because signers from initial transfer are not accessible

mod instructions;
use instructions::*;

declare_id!("FjcHckEgXcBhFmSGai3FRpDLiT6hbpV893n8iTxVd81g");

/// Wrapped SOL, the token the fee is charged in.
pub const WSOL_MINT: Pubkey = pubkey!("So11111111111111111111111111111111111111112");

#[error_code]
pub enum TransferError {
    #[msg("Amount Too big")]
    AmountTooBig,
    #[msg("The token is not currently transferring")]
    IsNotCurrentlyTransferring,
    #[msg("The mint's transfer hook is not this program")]
    MintDoesNotUseThisHook,
    #[msg("The transfer counter would overflow")]
    CounterOverflow,
    #[msg("The fee token is not wrapped SOL")]
    FeeTokenIsNotWrappedSol,
}

#[program]
pub mod transfer_hook {
    use super::*;

    #[instruction(discriminator = InitializeExtraAccountMetaListInstruction::SPL_DISCRIMINATOR_SLICE)]
    pub fn initialize_extra_account_meta_list(
        context: Context<InitializeExtraAccountMetaListAccountConstraints>,
    ) -> Result<()> {
        instructions::initialize_extra_account_meta_list::handler(context)
    }

    #[instruction(discriminator = ExecuteInstruction::SPL_DISCRIMINATOR_SLICE)]
    pub fn transfer_hook(
        context: Context<TransferHookAccountConstraints>,
        amount: u64,
    ) -> Result<()> {
        instructions::transfer_hook::handler(context, amount)
    }
}

pub fn check_is_transferring(context: &Context<TransferHookAccountConstraints>) -> Result<()> {
    let source_token_info = context.accounts.source_token.to_account_info();
    let mut account_data_ref: RefMut<&mut [u8]> = source_token_info.try_borrow_mut_data()?;
    let mut account = PodStateWithExtensionsMut::<PodAccount>::unpack(*account_data_ref)
        .map_err(|_| ProgramError::InvalidAccountData)?;
    let account_extension = account
        .get_extension_mut::<TransferHookAccount>()
        .map_err(|_| ProgramError::InvalidAccountData)?;

    if !bool::from(account_extension.transferring) {
        return err!(TransferError::IsNotCurrentlyTransferring);
    }

    Ok(())
}

/// The `transferring` flag on a token account says the Token Extensions
/// program is calling a transfer hook, but not which one. The mint names its
/// hook program, so requiring that to be this program means the flag was set
/// for a call into this hook, with accounts the Token Extensions program chose.
/// Without it, the hook program of any other mint could call this one while
/// its own transfer is running and charge a wallet that never sent this token.
pub fn check_mint_uses_this_hook(context: &Context<TransferHookAccountConstraints>) -> Result<()> {
    let mint_info = context.accounts.mint.to_account_info();
    let mint_data = mint_info.try_borrow_data()?;
    let mint = PodStateWithExtensions::<PodMint>::unpack(&mint_data)
        .map_err(|_| ProgramError::InvalidAccountData)?;
    let hook = mint
        .get_extension::<TransferHook>()
        .map_err(|_| error!(TransferError::MintDoesNotUseThisHook))?;
    if hook.program_id.0.to_bytes() != crate::ID.to_bytes() {
        return err!(TransferError::MintDoesNotUseThisHook);
    }

    Ok(())
}

// Define extra account metas to store on extra_account_meta_list account
pub fn handle_extra_account_metas() -> Result<Vec<ExtraAccountMeta>> {
    // When the token2022 program CPIs to the transfer_hook instruction on this program,
    // the accounts are provided in order defined specified the list:

    // index 0-3 are the accounts required for token transfer (source, mint, destination, owner)
    // index 4 is address of ExtraAccountMetaList account

    let token_program_id = Token::id();
    let ata_program_id = AssociatedToken::id();

    Ok(vec![
        // index 5, wrapped SOL mint
        ExtraAccountMeta::new_with_pubkey(&WSOL_MINT, false, false)
            .map_err(|_| ProgramError::InvalidArgument)?,
        // index 6, token program (for wsol token transfer)
        ExtraAccountMeta::new_with_pubkey(&token_program_id, false, false)
            .map_err(|_| ProgramError::InvalidArgument)?,
        // index 7, associated token program
        ExtraAccountMeta::new_with_pubkey(&ata_program_id, false, false)
            .map_err(|_| ProgramError::InvalidArgument)?,
        // index 8, delegate PDA
        ExtraAccountMeta::new_with_seeds(
            &[Seed::Literal {
                bytes: b"delegate".to_vec(),
            }],
            false, // is_signer
            true,  // is_writable
        )
        .map_err(|_| ProgramError::InvalidArgument)?,
        // index 9, delegate wrapped SOL token account
        ExtraAccountMeta::new_external_pda_with_seeds(
            7, // associated token program index
            &[
                Seed::AccountKey { index: 8 }, // owner index (delegate PDA)
                Seed::AccountKey { index: 6 }, // token program index
                Seed::AccountKey { index: 5 }, // wsol mint index
            ],
            false, // is_signer
            true,  // is_writable
        )
        .map_err(|_| ProgramError::InvalidArgument)?,
        // index 10, sender wrapped SOL token account
        ExtraAccountMeta::new_external_pda_with_seeds(
            7, // associated token program index
            &[
                Seed::AccountKey { index: 3 }, // owner index
                Seed::AccountKey { index: 6 }, // token program index
                Seed::AccountKey { index: 5 }, // wsol mint index
            ],
            false, // is_signer
            true,  // is_writable
        )
        .map_err(|_| ProgramError::InvalidArgument)?,
        ExtraAccountMeta::new_with_seeds(
            &[
                // Each token has its own counter: the seeds are "counter"
                // and the address of the mint (account index 1).
                Seed::Literal {
                    bytes: b"counter".to_vec(),
                },
                Seed::AccountKey { index: 1 },
            ],
            false, // is_signer
            true,  // is_writable
        )
        .map_err(|_| ProgramError::InvalidArgument)?,
    ])
}

/// Returns the count of extra account metas (avoids the error conversion issue in #[account] attributes)
pub fn handle_extra_account_metas_count() -> usize {
    7 // wsol_mint, token_program, ata_program, delegate, delegate_wsol, sender_wsol, counter
}

#[account]
#[derive(InitSpace)]
pub struct CounterAccount {
    /// How many times the token has been transferred. A `u64` cannot fill
    /// up in practice. A one-byte count would reach 255, and the hook would
    /// then fail on every transfer.
    pub counter: u64,
    /// Canonical bump for this PDA.
    pub bump: u8,
}
