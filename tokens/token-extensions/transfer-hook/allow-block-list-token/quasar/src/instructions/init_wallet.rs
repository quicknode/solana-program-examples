use quasar_lang::pda::Seeds;
use quasar_lang::prelude::*;
use quasar_lang::sysvar::RentSource;
use solana_msg::sol_log;

use crate::constants::{AB_WALLET_SEED, CONFIG_SEED};
use crate::errors;
use crate::state::{AB_WALLET_SIZE, CONFIG_SIZE, read_config_authority, write_ab_wallet};

#[derive(Accounts)]
pub struct InitWalletAccountConstraints {
    #[account(mut)]
    pub authority: Signer,
    pub config: UncheckedAccount,
    pub wallet: UncheckedAccount,
    #[account(mut)]
    pub ab_wallet: UncheckedAccount,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
pub fn handle_init_wallet(
    accounts: &mut InitWalletAccountConstraints,
    allowed: bool,
) -> Result<()> {
    // Verify config PDA
    let (config_pda, _) = Seeds::new([CONFIG_SEED]).canonical(&crate::ID)?;
    if accounts.config.address() != &config_pda {
        return Err(ProgramError::InvalidSeeds);
    }

    // Verify authority matches config
    let config_data = accounts.config.data();
    if config_data.len() < CONFIG_SIZE as usize {
        return Err(ProgramError::UninitializedAccount);
    }
    let stored_authority = read_config_authority(config_data);
    if stored_authority != accounts.authority.address().as_ref() {
        return Err(errors::unauthorized());
    }

    // Create ABWallet PDA
    let wallet_key = *accounts.wallet.address();
    let (ab_wallet_pda, bump) =
        Seeds::new([AB_WALLET_SEED, wallet_key.as_ref()]).canonical(&crate::ID)?;
    if accounts.ab_wallet.address() != &ab_wallet_pda {
        return Err(ProgramError::InvalidSeeds);
    }

    let signer = Seeds::new([AB_WALLET_SEED, wallet_key.as_ref()]).with_bump(bump);
    quasar_lang::system::create(
        &accounts.system_program,
        &accounts.authority,
        &mut accounts.ab_wallet,
        AB_WALLET_SIZE as usize,
        &crate::ID,
        Some(&signer),
        &RentSource::new(None),
    )?;

    // Write wallet data
    write_ab_wallet(accounts.ab_wallet.data_mut(), &wallet_key, allowed);

    sol_log("Wallet entry created");
    Ok(())
}
