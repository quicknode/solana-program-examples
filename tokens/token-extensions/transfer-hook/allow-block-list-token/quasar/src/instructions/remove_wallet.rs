use quasar_lang::prelude::*;

use crate::constants::{AB_WALLET_SEED, CONFIG_SEED};
use crate::errors;
use crate::state::{read_config_authority, read_wallet_address, AB_WALLET_SIZE, CONFIG_SIZE};

#[derive(Accounts)]
pub struct RemoveWalletAccountConstraints {
    #[account(mut)]
    pub authority: Signer,
    pub config: UncheckedAccount,
    #[account(mut)]
    pub ab_wallet: UncheckedAccount,
}

#[inline(always)]
pub fn handle_remove_wallet(
    accounts: &mut RemoveWalletAccountConstraints,
) -> Result<(), ProgramError> {
    // Verify config PDA
    let (config_pda, _) = quasar_lang::pda::try_find_program_address(&[CONFIG_SEED], &crate::ID)?;
    if accounts.config.to_account_view().address() != &config_pda {
        return Err(ProgramError::InvalidSeeds);
    }

    // Verify authority
    let config_view = accounts.config.to_account_view();
    let config_data = config_view.try_borrow()?;
    if config_data.len() < CONFIG_SIZE as usize {
        return Err(ProgramError::UninitializedAccount);
    }
    let stored_authority = read_config_authority(&config_data);
    if stored_authority != accounts.authority.to_account_view().address().as_ref() {
        return Err(errors::unauthorized());
    }
    drop(config_data);

    // The account being closed must be a wallet entry: owned by this
    // program, the size of a wallet entry, and at the address derived from
    // the wallet it stores. Accounts here carry no type tag, so without this
    // check the instruction would close any account the program owns, such
    // as the config or a mint's ExtraAccountMetaList.
    let wallet_view = accounts.ab_wallet.to_account_view();
    if !wallet_view.owned_by(&crate::ID) {
        return Err(ProgramError::IllegalOwner);
    }
    let wallet_data = wallet_view.try_borrow()?;
    if wallet_data.len() != AB_WALLET_SIZE as usize {
        return Err(ProgramError::InvalidAccountData);
    }
    let (ab_wallet_pda, _) = quasar_lang::pda::try_find_program_address(
        &[AB_WALLET_SEED, read_wallet_address(&wallet_data)],
        &crate::ID,
    )?;
    if wallet_view.address() != &ab_wallet_pda {
        return Err(ProgramError::InvalidSeeds);
    }
    drop(wallet_data);

    // Close the ABWallet account: transfer all lamports to authority, zero data.
    let wallet_lamports = wallet_view.lamports();
    let authority_view = accounts.authority.to_account_view();

    // Move lamports: drain wallet, credit authority
    set_lamports(wallet_view, 0);
    set_lamports(authority_view, authority_view.lamports() + wallet_lamports);

    // Zero the account data
    let mview =
        unsafe { &mut *(&mut accounts.ab_wallet as *mut UncheckedAccount as *mut AccountView) };
    let mut data = mview.try_borrow_mut()?;
    for byte in data.iter_mut() {
        *byte = 0;
    }

    log("Wallet entry removed");
    Ok(())
}
