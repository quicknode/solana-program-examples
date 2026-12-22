#![no_std]

use {
    quasar_lang::{prelude::*, sysvar::RentSource, wrapper::ProgramId},
    quasar_spl::prelude::Token2022,
    solana_msg::sol_log,
};

declare_id!("1qahDxKHeCLZhbBU2NyMU6vQCQmEUmdeSEBrG5drffK");

/// SPL Transfer Hook Interface discriminators (SHA-256 prefix).
const EXECUTE_DISCRIMINATOR: [u8; 8] = [105, 37, 101, 197, 75, 251, 102, 26];

/// The ExtraAccountMetaList PDA of a mint: ["extra-account-metas", mint].
#[derive(Seeds)]
#[seeds(b"extra-account-metas", mint: Address)]
pub struct ExtraAccountMetas;

/// The counter PDA of a wallet: ["counter", owner].
#[derive(Seeds)]
#[seeds(b"counter", owner: Address)]
pub struct CounterPda;

/// The data of the transfer hook interface's Execute instruction: the amount
/// being transferred.
#[derive(InstructionData)]
pub struct ExecuteArgs {
    pub amount: u64,
}

/// Transfer hook that uses account data as a PDA seed. The counter PDA is
/// seeded by ["counter", owner_pubkey] where the owner pubkey is read from
/// the source token account data at runtime by the Token Extensions program.
///
/// Every discriminator is 8 bytes wide, as the transfer hook interface's are.
#[program]
mod quasar_transfer_hook_account_data_as_seed {
    use super::*;

    /// Create the ExtraAccountMetaList PDA (with 1 extra account: counter PDA
    /// whose seed includes account data from the source token account) and the
    /// counter PDA itself.
    /// Discriminator = sha256("spl-transfer-hook-interface:initialize-extra-account-metas")[:8]
    #[instruction([43, 34, 13, 49, 167, 88, 235, 235])]
    pub fn initialize_extra_account_meta_list(
        mut ctx: Ctx<InitializeExtraAccountMetaListAccountConstraints>,
    ) -> Result<()> {
        handle_initialize_extra_account_meta_list(&mut ctx.accounts)
    }

    /// Transfer hook handler - increments a per-owner counter on each transfer.
    /// Discriminator = sha256("spl-transfer-hook-interface:execute")[:8]
    #[instruction([105, 37, 101, 197, 75, 251, 102, 26])]
    pub fn transfer_hook(mut ctx: Ctx<TransferHookAccountConstraints, ExecuteArgs>) -> Result<()> {
        handle_transfer_hook(&mut ctx.accounts)
    }
}

// ---------------------------------------------------------------------------
// InitializeExtraAccountMetaList
// ---------------------------------------------------------------------------

#[derive(Accounts)]
pub struct InitializeExtraAccountMetaListAccountConstraints {
    #[account(mut)]
    pub payer: Signer,
    /// ExtraAccountMetaList PDA: ["extra-account-metas", mint]
    #[account(mut, seeds(mint))]
    pub extra_account_meta_list: Pda<UncheckedAccount, ExtraAccountMetas>,
    pub mint: UncheckedAccount,
    /// Counter PDA: ["counter", payer_key]
    #[account(mut, seeds(payer))]
    pub counter_account: Pda<UncheckedAccount, CounterPda>,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
pub fn handle_initialize_extra_account_meta_list(
    accounts: &mut InitializeExtraAccountMetaListAccountConstraints,
) -> Result<()> {
    // ExtraAccountMetaList with 1 extra account.
    // ExtraAccountMeta for a PDA with seeds [Literal("counter"), AccountData(0, 32, 32)]:
    //   The AccountData seed resolves the owner pubkey from account_index=0
    //   (source_token) at data_index=32 (owner field offset), length=32.
    //
    // TLV layout:
    //   [8 bytes: Execute discriminator]
    //   [4 bytes: data length]
    //   [4 bytes: PodSlice count = 1]
    //   [35 bytes: ExtraAccountMeta entry]
    // Total = 51 bytes
    let meta_list_size = 51;
    let rent = RentSource::new(None);

    // Create the list, rent exempt and owned by this program. The PDA signs
    // for its own creation.
    let signer =
        ExtraAccountMetas::seeds(&accounts.mint).with_bump(accounts.extra_account_meta_list.bump());
    quasar_lang::system::create(
        &accounts.system_program,
        &accounts.payer,
        &mut accounts.extra_account_meta_list,
        meta_list_size,
        &crate::ID,
        Some(&signer),
        &rent,
    )?;

    // Write TLV data
    let data = accounts.extra_account_meta_list.data_mut();

    data[0..8].copy_from_slice(&EXECUTE_DISCRIMINATOR);
    data[8..12].copy_from_slice(&39u32.to_le_bytes()); // data length: 4 + 35
    data[12..16].copy_from_slice(&1u32.to_le_bytes()); // count = 1

    // ExtraAccountMeta for counter PDA seeded by ["counter", AccountData(0, 32, 32)]
    data[16] = 1; // discriminator: PDA from seeds
    // The seeds, packed one after another the way the Token Extensions
    // program reads them, with no count in front and zeros after the last.
    let mut config = [0u8; 32];
    // Seed 0: Literal "counter"
    config[0] = 1; // seed type: literal
    config[1] = 7; // literal length
    config[2..9].copy_from_slice(b"counter");
    // Seed 1: AccountData(account_index=0, data_index=32, length=32)
    config[9] = 4; // seed type: account data
    config[10] = 0; // account_index
    config[11] = 32; // data_index
    config[12] = 32; // length
    data[17..49].copy_from_slice(&config);
    data[49] = 0; // is_signer = false
    data[50] = 1; // is_writable = true

    // Create the counter PDA (seeded by payer key for this init): 8 zeroed
    // header bytes, then the u64 count.
    let counter_size = 16;
    let counter_signer =
        CounterPda::seeds(&accounts.payer).with_bump(accounts.counter_account.bump());
    quasar_lang::system::create(
        &accounts.system_program,
        &accounts.payer,
        &mut accounts.counter_account,
        counter_size,
        &crate::ID,
        Some(&counter_signer),
        &rent,
    )?;

    sol_log("Extra account meta list and counter initialized");
    Ok(())
}

// ---------------------------------------------------------------------------
// TransferHook
// ---------------------------------------------------------------------------

#[derive(Accounts)]
pub struct TransferHookAccountConstraints {
    pub source_token: UncheckedAccount,
    pub mint: UncheckedAccount,
    pub destination_token: UncheckedAccount,
    pub owner: UncheckedAccount,
    pub extra_account_meta_list: UncheckedAccount,
    /// Counter PDA resolved by Token Extensions using account data seeds
    #[account(mut)]
    pub counter_account: UncheckedAccount,
}

#[inline(always)]
pub fn handle_transfer_hook(accounts: &mut TransferHookAccountConstraints) -> Result<()> {
    // Fail unless the Token Extensions program is running this hook for a
    // transfer out of `source_token`.
    check_is_transferring(
        &accounts.source_token,
        accounts.mint.address(),
        accounts.owner.address(),
    )?;

    // The counter is the `counter` account of the wallet sending the tokens.
    // The hook writes to it, so any other account of this program passed
    // here, such as a mint's ExtraAccountMetaList, would have its bytes
    // overwritten. The seeds are checked here, after the transfer check, so
    // a call outside a transfer fails with that error first.
    let (counter_pda, _) = CounterPda::seeds(&accounts.owner).canonical(&crate::ID)?;
    if accounts.counter_account.address() != &counter_pda {
        return Err(ProgramError::InvalidSeeds);
    }
    if accounts.counter_account.owner() != &crate::ID {
        return Err(ProgramError::IllegalOwner);
    }

    let data = accounts.counter_account.data_mut();

    if data.len() < 16 {
        return Err(ProgramError::AccountDataTooSmall);
    }

    let mut counter_bytes = [0u8; 8];
    counter_bytes.copy_from_slice(&data[8..16]);
    let counter = u64::from_le_bytes(counter_bytes);

    let new_counter = counter
        .checked_add(1)
        .ok_or(ProgramError::ArithmeticOverflow)?;

    data[8..16].copy_from_slice(&new_counter.to_le_bytes());

    sol_log("Transfer hook: per-owner counter incremented");
    Ok(())
}

// ---------------------------------------------------------------------------
// Only the Token Extensions program, during a transfer, may run the hook
// ---------------------------------------------------------------------------

/// Errors with the same codes as the Anchor versions of this program, which
/// number their variants from 6000.
#[error_code]
pub enum TransferError {
    /// The amount is too big. Unused here; it keeps the codes below the same
    /// as the Anchor versions'.
    AmountTooBig,
    /// The source token account is not in the middle of a transfer (6001).
    IsNotCurrentlyTransferring,
}

/// Layout of a Token Extensions token account: the mint's address, the
/// owner's address, and the rest of the 165 base bytes; one byte saying the
/// account is a token account; then the extensions, each a 2-byte type, a
/// 2-byte length and its data.
const TOKEN_ACCOUNT_MINT_END: usize = 32;
const TOKEN_ACCOUNT_OWNER_END: usize = 64;
const TOKEN_ACCOUNT_BASE_LENGTH: usize = 165;
const ACCOUNT_TYPE_TOKEN_ACCOUNT: u8 = 2;
const EXTENSION_HEADER_LENGTH: usize = 4;
/// The extension every account of a token with a transfer hook carries. Its
/// one byte is 1 only while the Token Extensions program is moving tokens out
/// of or into the account.
const TRANSFER_HOOK_ACCOUNT_EXTENSION: u16 = 15;

/// Fail unless `source_token` is a token account of `mint`, owned by `owner`,
/// that the Token Extensions program is transferring from right now.
///
/// Anyone can send this program a transfer hook instruction. Without this
/// check a direct call would be counted as a transfer that never happened.
fn check_is_transferring(
    source_token: &UncheckedAccount,
    mint: &Address,
    owner: &Address,
) -> Result<()> {
    if source_token.owner() != &Token2022::ID {
        return Err(ProgramError::IllegalOwner);
    }
    let data = source_token.data();
    if data.len() <= TOKEN_ACCOUNT_BASE_LENGTH
        || data[TOKEN_ACCOUNT_BASE_LENGTH] != ACCOUNT_TYPE_TOKEN_ACCOUNT
        || &data[..TOKEN_ACCOUNT_MINT_END] != mint.as_ref()
        || &data[TOKEN_ACCOUNT_MINT_END..TOKEN_ACCOUNT_OWNER_END] != owner.as_ref()
    {
        return Err(ProgramError::InvalidAccountData);
    }

    let mut offset = TOKEN_ACCOUNT_BASE_LENGTH + 1;
    while offset + EXTENSION_HEADER_LENGTH <= data.len() {
        let extension_type = u16::from_le_bytes([data[offset], data[offset + 1]]);
        let length = u16::from_le_bytes([data[offset + 2], data[offset + 3]]) as usize;
        let start = offset + EXTENSION_HEADER_LENGTH;
        if start + length > data.len() {
            break;
        }
        if extension_type == TRANSFER_HOOK_ACCOUNT_EXTENSION {
            if length >= 1 && data[start] == 1 {
                return Ok(());
            }
            break;
        }
        offset = start + length;
    }

    Err(TransferError::IsNotCurrentlyTransferring.into())
}
