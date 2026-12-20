#![cfg_attr(not(test), no_std)]

use quasar_lang::sysvars::Sysvar;
use quasar_lang::{cpi::Seed, prelude::*};

#[cfg(test)]
mod tests;

declare_id!("FjcHckEgXcBhFmSGai3FRpDLiT6hbpV893n8iTxVd81g");

/// SPL Transfer Hook Interface discriminators (SHA-256 prefix).
#[allow(dead_code)]
const EXECUTE_DISCRIMINATOR: [u8; 8] = [105, 37, 101, 197, 75, 251, 102, 26];

/// The loader that owns every upgradeable program and its `ProgramData`
/// account.
const UPGRADEABLE_LOADER_ID: Address = address!("BPFLoaderUpgradeab1e11111111111111111111111");

/// Layout of a `ProgramData` account: a 4-byte tag, the 8-byte slot of the
/// last deploy, a 1-byte flag saying whether there is an upgrade authority,
/// then the authority's 32-byte address.
const PROGRAM_DATA_TAG: [u8; 4] = [3, 0, 0, 0];
const HAS_UPGRADE_AUTHORITY_OFFSET: usize = 12;
const UPGRADE_AUTHORITY_OFFSET: usize = 13;
const UPGRADE_AUTHORITY_END: usize = UPGRADE_AUTHORITY_OFFSET + 32;

/// Offset of the `owner` field in a token account's data.
const TOKEN_ACCOUNT_OWNER_OFFSET: usize = 32;

/// Transfer hook with an on/off switch per wallet. An admin can enable or
/// disable transfers for individual wallets. The hook checks the sender's
/// switch account before allowing a transfer.
#[program]
mod quasar_transfer_hook_switch {
    use super::*;

    /// Set up or change the admin. The program's upgrade authority names the
    /// first admin; after that only the current admin can change it.
    #[instruction(discriminator = [0, 0, 0, 0, 0, 0, 0, 1])]
    pub fn configure_admin(ctx: Ctx<ConfigureAdminAccountConstraints>) -> Result<(), ProgramError> {
        handle_configure_admin(&mut ctx.accounts)
    }

    /// Create the ExtraAccountMetaList PDA.
    /// Discriminator = sha256("spl-transfer-hook-interface:initialize-extra-account-metas")[:8]
    #[instruction(discriminator = [43, 34, 13, 49, 167, 88, 235, 235])]
    pub fn initialize_extra_account_metas_list(
        ctx: Ctx<InitializeExtraAccountMetasAccountConstraints>,
    ) -> Result<(), ProgramError> {
        handle_initialize_extra_account_metas_list(&mut ctx.accounts)
    }

    /// Toggle the transfer switch for a wallet.
    #[instruction(discriminator = [0, 0, 0, 0, 0, 0, 0, 3])]
    pub fn switch(ctx: Ctx<SwitchAccountConstraints>, on: u8) -> Result<(), ProgramError> {
        handle_switch(&mut ctx.accounts, on != 0)
    }

    /// Transfer hook handler - checks the sender's switch is on.
    /// Discriminator = sha256("spl-transfer-hook-interface:execute")[:8]
    #[instruction(discriminator = [105, 37, 101, 197, 75, 251, 102, 26])]
    pub fn transfer_hook(
        ctx: Ctx<TransferHookAccountConstraints>,
        _amount: u64,
    ) -> Result<(), ProgramError> {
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
fn handle_configure_admin(
    accounts: &mut ConfigureAdminAccountConstraints,
) -> Result<(), ProgramError> {
    let view = accounts.admin_config.to_account_view();
    let data = view.try_borrow()?;

    // If already initialised, verify caller is the current admin
    if data.len() >= 33 && data[32] != 0 {
        let admin_address = accounts.admin.to_account_view().address();
        if &data[0..32] != admin_address.as_ref() {
            log("Only the current admin can change the admin");
            return Err(ProgramError::IllegalOwner);
        }
    } else {
        // Nobody is admin yet. Only the wallet that can upgrade the program
        // may name the first one: it already controls the program's code, so
        // this trusts nobody new. Without this check the first wallet to call
        // would become admin.
        let (program_data_pda, _) = quasar_lang::pda::try_find_program_address(
            &[crate::ID.as_ref()],
            &UPGRADEABLE_LOADER_ID,
        )?;
        let program_data_view = accounts.program_data.to_account_view();
        if program_data_view.address() != &program_data_pda {
            return Err(ProgramError::InvalidSeeds);
        }
        if !program_data_view.owned_by(&UPGRADEABLE_LOADER_ID) {
            return Err(ProgramError::IllegalOwner);
        }
        let program_data = program_data_view.try_borrow()?;
        let admin_address = accounts.admin.to_account_view().address();
        if program_data.len() < UPGRADE_AUTHORITY_END
            || program_data[..PROGRAM_DATA_TAG.len()] != PROGRAM_DATA_TAG
            || program_data[HAS_UPGRADE_AUTHORITY_OFFSET] != 1
            || &program_data[UPGRADE_AUTHORITY_OFFSET..UPGRADE_AUTHORITY_END]
                != admin_address.as_ref()
        {
            log("Only the upgrade authority can set the first admin");
            return Err(ProgramError::IncorrectAuthority);
        }
    }
    drop(data);

    // Create or reuse admin_config PDA
    let (admin_config_pda, bump) =
        quasar_lang::pda::try_find_program_address(&[b"admin-config"], &crate::ID)?;
    if accounts.admin_config.to_account_view().address() != &admin_config_pda {
        return Err(ProgramError::InvalidSeeds);
    }

    // If account doesn't exist, create it
    if accounts.admin_config.to_account_view().data_len() == 0 {
        let size: u64 = 33; // 32 admin + 1 flag
        let lamports = Rent::get()?.try_minimum_balance(size as usize)?;
        let bump_bytes = [bump];
        let seeds = [
            Seed::from(b"admin-config" as &[u8]),
            Seed::from(&bump_bytes as &[u8]),
        ];
        accounts
            .system_program
            .create_account(
                &accounts.admin,
                &accounts.admin_config,
                lamports,
                size,
                &crate::ID,
            )
            .invoke_signed(&seeds)?;
    }

    // Write new admin
    let mview =
        unsafe { &mut *(&mut accounts.admin_config as *mut UncheckedAccount as *mut AccountView) };
    let mut data = mview.try_borrow_mut()?;
    let new_admin_address = accounts.new_admin.to_account_view().address();
    data[0..32].copy_from_slice(new_admin_address.as_ref());
    data[32] = 1; // is_initialised

    log("Admin configured");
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
) -> Result<(), ProgramError> {
    // 1 extra account: the switch PDA of the wallet that owns the source token
    // account, seeded by [AccountData(account 0, bytes 32..64)].
    let meta_list_size: u64 = 51; // 8 + 4 + 4 + 35
    let lamports = Rent::get()?.try_minimum_balance(meta_list_size as usize)?;

    let mint_address = accounts.token_mint.to_account_view().address();
    let (expected_pda, bump) = quasar_lang::pda::try_find_program_address(
        &[b"extra-account-metas", mint_address.as_ref()],
        &crate::ID,
    )?;
    if accounts
        .extra_account_metas_list
        .to_account_view()
        .address()
        != &expected_pda
    {
        return Err(ProgramError::InvalidSeeds);
    }

    let bump_bytes = [bump];
    let seeds = [
        Seed::from(b"extra-account-metas" as &[u8]),
        Seed::from(mint_address.as_ref()),
        Seed::from(&bump_bytes as &[u8]),
    ];

    accounts
        .system_program
        .create_account(
            &accounts.payer,
            &accounts.extra_account_metas_list,
            lamports,
            meta_list_size,
            &crate::ID,
        )
        .invoke_signed(&seeds)?;

    let view = unsafe {
        &mut *(&mut accounts.extra_account_metas_list as *mut UncheckedAccount as *mut AccountView)
    };
    let mut data = view.try_borrow_mut()?;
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

    log("Extra account metas list initialized");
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
fn handle_switch(accounts: &mut SwitchAccountConstraints, on: bool) -> Result<(), ProgramError> {
    // The admin config is the program's `admin-config` account. Without this
    // check any account holding a public key followed by a non-zero byte,
    // such as a wallet's own switch account, would pass as the admin config.
    let (admin_config_pda, _) =
        quasar_lang::pda::try_find_program_address(&[b"admin-config"], &crate::ID)?;
    let config_view = accounts.admin_config.to_account_view();
    if config_view.address() != &admin_config_pda {
        return Err(ProgramError::InvalidSeeds);
    }
    if !config_view.owned_by(&crate::ID) {
        return Err(ProgramError::IllegalOwner);
    }

    // Verify admin
    let config_data = config_view.try_borrow()?;
    if config_data.len() < 33 || config_data[32] == 0 {
        return Err(ProgramError::UninitializedAccount);
    }
    let admin_address = accounts.admin.to_account_view().address();
    if &config_data[0..32] != admin_address.as_ref() {
        log("Only admin can switch");
        return Err(ProgramError::IllegalOwner);
    }
    drop(config_data);

    // Create wallet switch PDA if needed
    let wallet_address = accounts.wallet.to_account_view().address();
    let (switch_pda, switch_bump) =
        quasar_lang::pda::try_find_program_address(&[wallet_address.as_ref()], &crate::ID)?;
    if accounts.wallet_switch.to_account_view().address() != &switch_pda {
        return Err(ProgramError::InvalidSeeds);
    }

    if accounts.wallet_switch.to_account_view().data_len() == 0 {
        let size: u64 = 33; // 32 wallet + 1 on
        let lamports = Rent::get()?.try_minimum_balance(size as usize)?;
        let switch_bump_bytes = [switch_bump];
        let switch_seeds = [
            Seed::from(wallet_address.as_ref()),
            Seed::from(&switch_bump_bytes as &[u8]),
        ];
        accounts
            .system_program
            .create_account(
                &accounts.admin,
                &accounts.wallet_switch,
                lamports,
                size,
                &crate::ID,
            )
            .invoke_signed(&switch_seeds)?;
    }

    let mview =
        unsafe { &mut *(&mut accounts.wallet_switch as *mut UncheckedAccount as *mut AccountView) };
    let mut data = mview.try_borrow_mut()?;
    data[0..32].copy_from_slice(wallet_address.as_ref());
    data[32] = if on { 1 } else { 0 };

    log("Switch toggled");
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
fn handle_transfer_hook(accounts: &mut TransferHookAccountConstraints) -> Result<(), ProgramError> {
    let switch_view = accounts.wallet_switch.to_account_view();
    let data = switch_view.try_borrow()?;

    if data.len() < 33 {
        log("Switch not initialized - transfers disabled by default");
        return Err(ProgramError::UninitializedAccount);
    }
    if !switch_view.owned_by(&crate::ID) {
        return Err(ProgramError::IllegalOwner);
    }

    // The switch must belong to the wallet that owns the tokens being moved.
    // A delegate can sign a transfer, so the transfer authority (`wallet`) is
    // not always the owner. If the hook used the authority's switch, a wallet
    // whose switch is off could approve a delegate whose switch is on and
    // move its tokens anyway.
    let source_view = accounts.source_token_account.to_account_view();
    let source_data = source_view.try_borrow()?;
    let owner_end = TOKEN_ACCOUNT_OWNER_OFFSET + 32;
    if source_data.len() < owner_end {
        return Err(ProgramError::InvalidAccountData);
    }
    if source_data[TOKEN_ACCOUNT_OWNER_OFFSET..owner_end] != data[0..32] {
        log("Switch does not belong to the wallet that owns the tokens");
        return Err(ProgramError::InvalidSeeds);
    }

    if data[32] != 1 {
        log("Transfer switch is OFF");
        return Err(ProgramError::InvalidArgument);
    }

    log("Transfer switch is ON - transfer allowed");
    Ok(())
}
