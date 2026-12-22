#![no_std]

use {
    quasar_lang::{pda::Seeds, prelude::*, sysvar::RentSource},
    solana_msg::sol_log,
};

declare_id!("FjcHckEgXcBhFmSGai3FRpDLiT6hbpV893n8iTxVd81g");

/// SPL Transfer Hook Interface discriminators (SHA-256 prefix).
const EXECUTE_DISCRIMINATOR: [u8; 8] = [105, 37, 101, 197, 75, 251, 102, 26];

/// The loader that owns every upgradeable program and its `ProgramData`
/// account.
const UPGRADEABLE_LOADER_ID: Address =
    Address::from_str_const("BPFLoaderUpgradeab1e11111111111111111111111");

/// Layout of a `ProgramData` account: a 4-byte tag, the 8-byte slot of the
/// last deploy, a 1-byte flag saying whether there is an upgrade authority,
/// then the authority's 32-byte address.
const PROGRAM_DATA_TAG: [u8; 4] = [3, 0, 0, 0];
const HAS_UPGRADE_AUTHORITY_OFFSET: usize = 12;
const UPGRADE_AUTHORITY_OFFSET: usize = 13;
const UPGRADE_AUTHORITY_END: usize = UPGRADE_AUTHORITY_OFFSET + 32;

/// Offset of the `owner` field in a token account's data.
const TOKEN_ACCOUNT_OWNER_OFFSET: usize = 32;

/// The seed of the program's one admin config account.
const ADMIN_CONFIG_SEED: &[u8] = b"admin-config";

/// Whether `switch` turns the wallet's transfers on (any non-zero byte) or off.
#[derive(InstructionData)]
pub struct SwitchArgs {
    pub on: u8,
}

/// The data of the transfer hook interface's Execute instruction: the amount
/// being transferred.
#[derive(InstructionData)]
pub struct ExecuteArgs {
    pub amount: u64,
}

/// Transfer hook with an on/off switch per wallet. An admin can enable or
/// disable transfers for individual wallets. The hook checks the sender's
/// switch account before allowing a transfer.
///
/// Every discriminator is 8 bytes wide, as the transfer hook interface's are.
#[program]
mod quasar_transfer_hook_switch {
    use super::*;

    /// Set up or change the admin. The program's upgrade authority names the
    /// first admin; after that only the current admin can change it.
    #[instruction([0, 0, 0, 0, 0, 0, 0, 1])]
    pub fn configure_admin(mut ctx: Ctx<ConfigureAdminAccountConstraints>) -> Result<()> {
        handle_configure_admin(&mut ctx.accounts)
    }

    /// Create the ExtraAccountMetaList PDA.
    /// Discriminator = sha256("spl-transfer-hook-interface:initialize-extra-account-metas")[:8]
    #[instruction([43, 34, 13, 49, 167, 88, 235, 235])]
    pub fn initialize_extra_account_metas_list(
        mut ctx: Ctx<InitializeExtraAccountMetasAccountConstraints>,
    ) -> Result<()> {
        handle_initialize_extra_account_metas_list(&mut ctx.accounts)
    }

    /// Toggle the transfer switch for a wallet.
    #[instruction([0, 0, 0, 0, 0, 0, 0, 3])]
    pub fn switch(mut ctx: Ctx<SwitchAccountConstraints, SwitchArgs>) -> Result<()> {
        let on = ctx.data.on != 0;
        handle_switch(&mut ctx.accounts, on)
    }

    /// Transfer hook handler - checks the sender's switch is on.
    /// Discriminator = sha256("spl-transfer-hook-interface:execute")[:8]
    #[instruction([105, 37, 101, 197, 75, 251, 102, 26])]
    pub fn transfer_hook(mut ctx: Ctx<TransferHookAccountConstraints, ExecuteArgs>) -> Result<()> {
        handle_transfer_hook(&mut ctx.accounts)
    }
}

// ---------------------------------------------------------------------------
// AdminConfig: [32 bytes admin pubkey] [1 byte is_initialised]
// WalletSwitch: [32 bytes wallet pubkey] [1 byte on]
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// ConfigureAdmin
// ---------------------------------------------------------------------------

#[derive(Accounts)]
pub struct ConfigureAdminAccountConstraints {
    #[account(mut)]
    pub admin: Signer,
    pub new_admin: UncheckedAccount,
    #[account(mut)]
    pub admin_config: UncheckedAccount,
    /// This program's `ProgramData` account, which the loader keeps at the
    /// address derived from the program's address. It stores the program's
    /// upgrade authority.
    pub program_data: UncheckedAccount,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
fn handle_configure_admin(accounts: &mut ConfigureAdminAccountConstraints) -> Result<()> {
    let data = accounts.admin_config.data();

    // If already initialised, verify caller is the current admin
    if data.len() >= 33 && data[32] != 0 {
        let admin_address = accounts.admin.address();
        if &data[0..32] != admin_address.as_ref() {
            sol_log("Only the current admin can change the admin");
            return Err(ProgramError::IllegalOwner);
        }
    } else {
        // Nobody is admin yet. Only the wallet that can upgrade the program
        // may name the first one: it already controls the program's code, so
        // this trusts nobody new. Without this check the first wallet to call
        // would become admin.
        let (program_data_pda, _) =
            Seeds::new([crate::ID.as_ref()]).canonical(&UPGRADEABLE_LOADER_ID)?;
        if accounts.program_data.address() != &program_data_pda {
            return Err(ProgramError::InvalidSeeds);
        }
        if accounts.program_data.owner() != &UPGRADEABLE_LOADER_ID {
            return Err(ProgramError::IllegalOwner);
        }
        let program_data = accounts.program_data.data();
        let admin_address = accounts.admin.address();
        if program_data.len() < UPGRADE_AUTHORITY_END
            || program_data[..PROGRAM_DATA_TAG.len()] != PROGRAM_DATA_TAG
            || program_data[HAS_UPGRADE_AUTHORITY_OFFSET] != 1
            || &program_data[UPGRADE_AUTHORITY_OFFSET..UPGRADE_AUTHORITY_END]
                != admin_address.as_ref()
        {
            sol_log("Only the upgrade authority can set the first admin");
            return Err(ProgramError::IncorrectAuthority);
        }
    }

    // Create or reuse admin_config PDA
    let (admin_config_pda, bump) = Seeds::new([ADMIN_CONFIG_SEED]).canonical(&crate::ID)?;
    if accounts.admin_config.address() != &admin_config_pda {
        return Err(ProgramError::InvalidSeeds);
    }

    // If account doesn't exist, create it
    if accounts.admin_config.data().is_empty() {
        let size = 33; // 32 admin + 1 flag
        let signer = Seeds::new([ADMIN_CONFIG_SEED]).with_bump(bump);
        quasar_lang::system::create(
            &accounts.system_program,
            &accounts.admin,
            &mut accounts.admin_config,
            size,
            &crate::ID,
            Some(&signer),
            &RentSource::new(None),
        )?;
    }

    // Write new admin
    let new_admin_address = *accounts.new_admin.address();
    let data = accounts.admin_config.data_mut();
    data[0..32].copy_from_slice(new_admin_address.as_ref());
    data[32] = 1; // is_initialised

    sol_log("Admin configured");
    Ok(())
}

// ---------------------------------------------------------------------------
// InitializeExtraAccountMetas
// ---------------------------------------------------------------------------

#[derive(Accounts)]
pub struct InitializeExtraAccountMetasAccountConstraints {
    #[account(mut)]
    pub payer: Signer,
    pub token_mint: UncheckedAccount,
    #[account(mut)]
    pub extra_account_metas_list: UncheckedAccount,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
fn handle_initialize_extra_account_metas_list(
    accounts: &mut InitializeExtraAccountMetasAccountConstraints,
) -> Result<()> {
    // 1 extra account: the switch PDA of the wallet that owns the source token
    // account, seeded by [AccountData(account 0, bytes 32..64)].
    let meta_list_size = 51; // 8 + 4 + 4 + 35

    let mint_address = accounts.token_mint.address();
    let (expected_pda, bump) =
        Seeds::new([b"extra-account-metas".as_slice(), mint_address.as_ref()])
            .canonical(&crate::ID)?;
    if accounts.extra_account_metas_list.address() != &expected_pda {
        return Err(ProgramError::InvalidSeeds);
    }

    let signer =
        Seeds::new([b"extra-account-metas".as_slice(), mint_address.as_ref()]).with_bump(bump);
    quasar_lang::system::create(
        &accounts.system_program,
        &accounts.payer,
        &mut accounts.extra_account_metas_list,
        meta_list_size,
        &crate::ID,
        Some(&signer),
        &RentSource::new(None),
    )?;

    let data = accounts.extra_account_metas_list.data_mut();
    data[0..8].copy_from_slice(&EXECUTE_DISCRIMINATOR);
    data[8..12].copy_from_slice(&39u32.to_le_bytes());
    data[12..16].copy_from_slice(&1u32.to_le_bytes());

    // ExtraAccountMeta: PDA seeded by the owner of the source token account.
    // The owner is read from the token account's data, not taken from the
    // transfer authority at index 3: the authority can be a delegate, and a
    // delegate's switch says nothing about the owner.
    data[16] = 1; // PDA from seeds
    let mut config = [0u8; 32];
    config[0] = 4; // seed type: account data
    config[1] = 0; // account index 0 (source token account)
    config[2] = TOKEN_ACCOUNT_OWNER_OFFSET as u8; // data index
    config[3] = 32; // length
    data[17..49].copy_from_slice(&config);
    data[49] = 0; // not signer
    data[50] = 0; // not writable (just reading switch state)

    sol_log("Extra account metas list initialized");
    Ok(())
}

// ---------------------------------------------------------------------------
// Switch
// ---------------------------------------------------------------------------

#[derive(Accounts)]
pub struct SwitchAccountConstraints {
    #[account(mut)]
    pub admin: Signer,
    pub wallet: UncheckedAccount,
    pub admin_config: UncheckedAccount,
    #[account(mut)]
    pub wallet_switch: UncheckedAccount,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
fn handle_switch(accounts: &mut SwitchAccountConstraints, on: bool) -> Result<()> {
    // The admin config is the program's `admin-config` account. Without this
    // check any account holding a public key followed by a non-zero byte,
    // such as a wallet's own switch account, would pass as the admin config.
    let (admin_config_pda, _) = Seeds::new([ADMIN_CONFIG_SEED]).canonical(&crate::ID)?;
    let config = &accounts.admin_config;
    if config.address() != &admin_config_pda {
        return Err(ProgramError::InvalidSeeds);
    }
    if config.owner() != &crate::ID {
        return Err(ProgramError::IllegalOwner);
    }

    // Verify admin
    let config_data = config.data();
    if config_data.len() < 33 || config_data[32] == 0 {
        return Err(ProgramError::UninitializedAccount);
    }
    let admin_address = accounts.admin.address();
    if &config_data[0..32] != admin_address.as_ref() {
        sol_log("Only admin can switch");
        return Err(ProgramError::IllegalOwner);
    }

    // Create wallet switch PDA if needed
    let wallet_address = *accounts.wallet.address();
    let (switch_pda, switch_bump) = Seeds::new([wallet_address.as_ref()]).canonical(&crate::ID)?;
    if accounts.wallet_switch.address() != &switch_pda {
        return Err(ProgramError::InvalidSeeds);
    }

    if accounts.wallet_switch.data().is_empty() {
        let size = 33; // 32 wallet + 1 on
        let switch_signer = Seeds::new([wallet_address.as_ref()]).with_bump(switch_bump);
        quasar_lang::system::create(
            &accounts.system_program,
            &accounts.admin,
            &mut accounts.wallet_switch,
            size,
            &crate::ID,
            Some(&switch_signer),
            &RentSource::new(None),
        )?;
    }

    let data = accounts.wallet_switch.data_mut();
    data[0..32].copy_from_slice(wallet_address.as_ref());
    data[32] = if on { 1 } else { 0 };

    sol_log("Switch toggled");
    Ok(())
}

// ---------------------------------------------------------------------------
// TransferHook
// ---------------------------------------------------------------------------

#[derive(Accounts)]
pub struct TransferHookAccountConstraints {
    pub source_token_account: UncheckedAccount,
    pub token_mint: UncheckedAccount,
    pub receiver_token_account: UncheckedAccount,
    /// The transfer authority: the owner of the source token account, or a
    /// delegate the owner approved. Not used to pick the switch.
    pub wallet: UncheckedAccount,
    pub extra_account_metas_list: UncheckedAccount,
    /// The switch PDA of the wallet that owns the source token account,
    /// resolved by Token Extensions
    pub wallet_switch: UncheckedAccount,
}

#[inline(always)]
fn handle_transfer_hook(accounts: &mut TransferHookAccountConstraints) -> Result<()> {
    let switch = &accounts.wallet_switch;
    let data = switch.data();

    if data.len() < 33 {
        sol_log("Switch not initialized - transfers disabled by default");
        return Err(ProgramError::UninitializedAccount);
    }
    if switch.owner() != &crate::ID {
        return Err(ProgramError::IllegalOwner);
    }

    // The switch must belong to the wallet that owns the tokens being moved.
    // A delegate can sign a transfer, so the transfer authority (`wallet`) is
    // not always the owner. If the hook used the authority's switch, a wallet
    // whose switch is off could approve a delegate whose switch is on and
    // move its tokens anyway.
    let source_data = accounts.source_token_account.data();
    let owner_end = TOKEN_ACCOUNT_OWNER_OFFSET + 32;
    if source_data.len() < owner_end {
        return Err(ProgramError::InvalidAccountData);
    }
    if source_data[TOKEN_ACCOUNT_OWNER_OFFSET..owner_end] != data[0..32] {
        sol_log("Switch does not belong to the wallet that owns the tokens");
        return Err(ProgramError::InvalidSeeds);
    }

    if data[32] != 1 {
        sol_log("Transfer switch is OFF");
        return Err(ProgramError::InvalidArgument);
    }

    sol_log("Transfer switch is ON - transfer allowed");
    Ok(())
}
