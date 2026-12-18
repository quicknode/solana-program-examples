use quasar_lang::pda::Seeds;
use quasar_lang::prelude::*;
use solana_msg::sol_log;

use crate::constants::{AB_WALLET_SEED, CONFIG_SEED};
use crate::errors;
use crate::state::{AB_WALLET_SIZE, CONFIG_SIZE, read_config_authority, read_wallet_address};

#[derive(Accounts)]
pub struct RemoveWalletAccountConstraints {
    #[account(mut)]
    pub authority: Signer,
    pub config: UncheckedAccount,
    #[account(mut)]
    pub ab_wallet: UncheckedAccount,
}

#[inline(always)]
pub fn handle_remove_wallet(accounts: &mut RemoveWalletAccountConstraints) -> Result<()> {
    // Verify config PDA
    let (config_pda, _) = Seeds::new([CONFIG_SEED]).canonical(&crate::ID)?;
    if accounts.config.address() != &config_pda {
        return Err(ProgramError::InvalidSeeds);
    }

    // Verify authority
    let config_data = accounts.config.data();
    if config_data.len() < CONFIG_SIZE as usize {
        return Err(ProgramError::UninitializedAccount);
    }
    let stored_authority = read_config_authority(config_data);
    if stored_authority != accounts.authority.address().as_ref() {
        return Err(errors::unauthorized());
    }

    // The account being closed must be a wallet entry: owned by this
    // program, the size of a wallet entry, and at the address derived from
    // the wallet it stores. Accounts here carry no type tag, so without this
    // check the instruction would close any account the program owns, such
    // as the config or a mint's ExtraAccountMetaList.
    let ab_wallet = &mut accounts.ab_wallet;
    if ab_wallet.owner() != &crate::ID {
        return Err(ProgramError::IllegalOwner);
    }
    let wallet_data = ab_wallet.data();
    if wallet_data.len() != AB_WALLET_SIZE as usize {
        return Err(ProgramError::InvalidAccountData);
    }
    let (ab_wallet_pda, _) =
        Seeds::new([AB_WALLET_SEED, read_wallet_address(wallet_data)]).canonical(&crate::ID)?;
    if ab_wallet.address() != &ab_wallet_pda {
        return Err(ProgramError::InvalidSeeds);
    }

    // Close the ABWallet account: transfer all lamports to authority, zero data.
    let wallet_lamports = ab_wallet.lamports();

    // Move lamports: drain wallet, credit authority
    ab_wallet.sub_lamports(wallet_lamports)?;
    accounts.authority.add_lamports(wallet_lamports)?;

    // Zero the account data
    accounts.ab_wallet.data_mut().fill(0);

    sol_log("Wallet entry removed");
    Ok(())
}
