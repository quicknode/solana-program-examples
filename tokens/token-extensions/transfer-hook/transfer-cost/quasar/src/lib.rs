#![cfg_attr(not(test), no_std)]

use quasar_lang::sysvars::Sysvar;
use quasar_lang::{cpi::Seed, prelude::*};
use quasar_spl::prelude::*;

#[cfg(test)]
mod tests;

declare_id!("FjcHckEgXcBhFmSGai3FRpDLiT6hbpV893n8iTxVd81g");

/// SPL Transfer Hook Interface discriminators (SHA-256 prefix).
const EXECUTE_DISCRIMINATOR: [u8; 8] = [105, 37, 101, 197, 75, 251, 102, 26];

/// Wrapped SOL, the token the hook charges its fee in.
const WSOL_MINT: Address = address!("So11111111111111111111111111111111111111112");

/// Transfer hook that charges a fee in wrapped SOL on every transfer: one
/// lamport of wrapped SOL for each unit of the token transferred.
///
/// A hook cannot take SOL from the sender directly, because the sender's
/// signature does not reach the hook. So every holder approves the hook's
/// `delegate` account to spend their wrapped SOL, and the hook, signing as
/// the delegate, moves the fee from the sender's wrapped SOL token account
/// to the delegate's.
#[program]
mod quasar_transfer_hook_cost {
    use super::*;

    /// Create the mint's ExtraAccountMetaList and its counter.
    /// Discriminator = sha256("spl-transfer-hook-interface:initialize-extra-account-metas")[:8]
    #[instruction(discriminator = [43, 34, 13, 49, 167, 88, 235, 235])]
    pub fn initialize_extra_account_meta_list(
        ctx: Ctx<InitializeExtraAccountMetaListAccountConstraints>,
    ) -> Result<(), ProgramError> {
        handle_initialize_extra_account_meta_list(&mut ctx.accounts)
    }

    /// Transfer hook handler: charges the fee and counts the transfer.
    /// Discriminator = sha256("spl-transfer-hook-interface:execute")[:8]
    #[instruction(discriminator = [105, 37, 101, 197, 75, 251, 102, 26])]
    pub fn transfer_hook(
        ctx: Ctx<TransferHookAccountConstraints>,
        amount: u64,
    ) -> Result<(), ProgramError> {
        handle_transfer_hook(&mut ctx.accounts, amount, ctx.bumps.delegate)
    }
}

// ---------------------------------------------------------------------------
// The mint's ExtraAccountMetaList
// ---------------------------------------------------------------------------

/// The extra accounts the hook needs, after the five every hook is passed
/// (0 source token account, 1 mint, 2 destination token account, 3 owner,
/// 4 this list). The Token Extensions program works each one out from the
/// list and passes them in this order, so they are accounts 5 to 11.
const EXTRA_ACCOUNT_COUNT: usize = 7;

/// One entry: a 1-byte kind, 32 bytes saying which account, a signer byte
/// and a writable byte.
const EXTRA_ACCOUNT_META_LENGTH: usize = 35;

/// The list's 8-byte type and 4-byte length, then a 4-byte count of entries.
const EXTRA_ACCOUNT_METAS_START: usize = 16;

/// Size of the mint's ExtraAccountMetaList account.
const EXTRA_ACCOUNT_META_LIST_SIZE: usize =
    EXTRA_ACCOUNT_METAS_START + EXTRA_ACCOUNT_COUNT * EXTRA_ACCOUNT_META_LENGTH;

/// Kinds of entry: an account at a fixed address, a PDA of this program, and
/// a PDA of the program at an account index (the kind is 128 plus the index).
const META_FIXED_ADDRESS: u8 = 0;
const META_PDA_OF_THIS_PROGRAM: u8 = 1;
const META_PDA_OF_PROGRAM_AT_INDEX: u8 = 128;

/// Kinds of PDA seed, as `spl-tlv-account-resolution` packs them: a literal
/// is `[1, length, bytes]` and the address of the account at an index is
/// `[3, index]`. Seeds follow one another with no count in front, and zeros
/// fill the rest of the 32 bytes.
const SEED_LITERAL: u8 = 1;
const SEED_ACCOUNT_ADDRESS: u8 = 3;

/// Indexes of the accounts the seeds below refer to.
const MINT_INDEX: u8 = 1;
const OWNER_INDEX: u8 = 3;
const WSOL_MINT_INDEX: u8 = 5;
const TOKEN_PROGRAM_INDEX: u8 = 6;
const ASSOCIATED_TOKEN_PROGRAM_INDEX: u8 = 7;
const DELEGATE_INDEX: u8 = 8;

/// The 32 bytes of an entry for a PDA whose seeds are `seeds`, already packed.
fn seeds_config(seeds: &[u8]) -> [u8; 32] {
    let mut config = [0u8; 32];
    config[..seeds.len()].copy_from_slice(seeds);
    config
}

/// The 32 bytes of an entry for the associated token account of the wallet
/// at `wallet_index`, for wrapped SOL. Its seeds are the wallet, the token
/// program and the mint, and it is a PDA of the associated token program.
fn wsol_token_account_config(wallet_index: u8) -> [u8; 32] {
    seeds_config(&[
        SEED_ACCOUNT_ADDRESS,
        wallet_index,
        SEED_ACCOUNT_ADDRESS,
        TOKEN_PROGRAM_INDEX,
        SEED_ACCOUNT_ADDRESS,
        WSOL_MINT_INDEX,
    ])
}

/// Write the list of extra accounts into a new ExtraAccountMetaList account.
fn write_extra_account_metas(data: &mut [u8]) {
    data[0..8].copy_from_slice(&EXECUTE_DISCRIMINATOR);
    // Length of what follows: the count and the entries.
    let length = (4 + EXTRA_ACCOUNT_COUNT * EXTRA_ACCOUNT_META_LENGTH) as u32;
    data[8..12].copy_from_slice(&length.to_le_bytes());
    data[12..16].copy_from_slice(&(EXTRA_ACCOUNT_COUNT as u32).to_le_bytes());

    let mut delegate_seeds = [0u8; 10];
    delegate_seeds[0] = SEED_LITERAL;
    delegate_seeds[1] = 8;
    delegate_seeds[2..].copy_from_slice(b"delegate");

    let mut counter_seeds = [0u8; 11];
    counter_seeds[0] = SEED_LITERAL;
    counter_seeds[1] = 7;
    counter_seeds[2..9].copy_from_slice(b"counter");
    counter_seeds[9] = SEED_ACCOUNT_ADDRESS;
    counter_seeds[10] = MINT_INDEX;

    let associated_token_account = META_PDA_OF_PROGRAM_AT_INDEX + ASSOCIATED_TOKEN_PROGRAM_INDEX;
    // (kind, which account, is writable). None of them signs.
    let metas: [(u8, [u8; 32], bool); EXTRA_ACCOUNT_COUNT] = [
        // 5: the wrapped SOL mint
        (META_FIXED_ADDRESS, WSOL_MINT.to_bytes(), false),
        // 6: the Token Program, which wrapped SOL belongs to
        (META_FIXED_ADDRESS, TokenProgram::ID.to_bytes(), false),
        // 7: the associated token program
        (
            META_FIXED_ADDRESS,
            AssociatedTokenProgram::ID.to_bytes(),
            false,
        ),
        // 8: the delegate, seeds ["delegate"]
        (
            META_PDA_OF_THIS_PROGRAM,
            seeds_config(&delegate_seeds),
            true,
        ),
        // 9: the delegate's wrapped SOL token account, which collects the fees
        (
            associated_token_account,
            wsol_token_account_config(DELEGATE_INDEX),
            true,
        ),
        // 10: the sender's wrapped SOL token account, which pays the fee
        (
            associated_token_account,
            wsol_token_account_config(OWNER_INDEX),
            true,
        ),
        // 11: this token's counter, seeds ["counter", mint]
        (META_PDA_OF_THIS_PROGRAM, seeds_config(&counter_seeds), true),
    ];

    for (index, (kind, config, is_writable)) in metas.iter().enumerate() {
        let start = EXTRA_ACCOUNT_METAS_START + index * EXTRA_ACCOUNT_META_LENGTH;
        data[start] = *kind;
        data[start + 1..start + 33].copy_from_slice(config);
        data[start + 33] = 0; // is_signer
        data[start + 34] = *is_writable as u8;
    }
}

// ---------------------------------------------------------------------------
// InitializeExtraAccountMetaList
// ---------------------------------------------------------------------------

#[derive(Accounts)]
pub struct InitializeExtraAccountMetaListAccountConstraints {
    #[account(mut)]
    pub payer: Signer,
    #[account(mut)]
    pub extra_account_meta_list: UncheckedAccount,
    pub mint: UncheckedAccount,
    #[account(mut)]
    pub counter_account: UncheckedAccount,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
fn handle_initialize_extra_account_meta_list(
    accounts: &mut InitializeExtraAccountMetaListAccountConstraints,
) -> Result<(), ProgramError> {
    let meta_list_size = EXTRA_ACCOUNT_META_LIST_SIZE as u64;
    let lamports = Rent::get()?.try_minimum_balance(EXTRA_ACCOUNT_META_LIST_SIZE)?;

    let mint_address = accounts.mint.to_account_view().address();
    let (expected_pda, bump) = quasar_lang::pda::try_find_program_address(
        &[b"extra-account-metas", mint_address.as_ref()],
        &crate::ID,
    )?;
    if accounts.extra_account_meta_list.to_account_view().address() != &expected_pda {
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
            &accounts.extra_account_meta_list,
            lamports,
            meta_list_size,
            &crate::ID,
        )
        .invoke_signed(&seeds)?;

    {
        let view = unsafe {
            &mut *(&mut accounts.extra_account_meta_list as *mut UncheckedAccount
                as *mut AccountView)
        };
        let mut data = view.try_borrow_mut()?;
        write_extra_account_metas(&mut data);
    }

    // Create counter PDA: an 8-byte header, then the count as a u64. A
    // one-byte count would reach 255, and the hook would then fail on every
    // transfer.
    let counter_size: u64 = 16;
    let counter_lamports = Rent::get()?.try_minimum_balance(counter_size as usize)?;

    let (counter_pda, counter_bump) = quasar_lang::pda::try_find_program_address(
        &[b"counter", mint_address.as_ref()],
        &crate::ID,
    )?;
    if accounts.counter_account.to_account_view().address() != &counter_pda {
        return Err(ProgramError::InvalidSeeds);
    }

    let counter_bump_bytes = [counter_bump];
    let counter_seeds = [
        Seed::from(b"counter" as &[u8]),
        Seed::from(mint_address.as_ref()),
        Seed::from(&counter_bump_bytes as &[u8]),
    ];
    accounts
        .system_program
        .create_account(
            &accounts.payer,
            &accounts.counter_account,
            counter_lamports,
            counter_size,
            &crate::ID,
        )
        .invoke_signed(&counter_seeds)?;

    log("Transfer cost hook initialized");
    Ok(())
}

// ---------------------------------------------------------------------------
// TransferHook
// ---------------------------------------------------------------------------

/// The account the hook signs as to collect the fee: seeds ["delegate"].
#[derive(Seeds)]
#[seeds(b"delegate")]
pub struct DelegatePda;

/// The order of these accounts is fixed. The first four are the accounts of
/// the transfer, the fifth is the mint's ExtraAccountMetaList, and the rest
/// are the accounts that list names. The Token Extensions program passes
/// them all when it calls the hook.
#[derive(Accounts)]
pub struct TransferHookAccountConstraints {
    pub source_token: UncheckedAccount,
    pub mint: UncheckedAccount,
    pub destination_token: UncheckedAccount,
    /// Owner of the source token account, who pays the fee.
    pub owner: UncheckedAccount,
    pub extra_account_meta_list: UncheckedAccount,
    pub wsol_mint: Account<Mint>,
    pub token_program: Program<TokenProgram>,
    pub associated_token_program: Program<AssociatedTokenProgram>,
    #[account(mut, address = DelegatePda::seeds())]
    pub delegate: UncheckedAccount,
    #[account(
        mut,
        token(mint = wsol_mint, authority = delegate, token_program = token_program),
    )]
    pub delegate_wsol_token_account: Account<Token>,
    #[account(
        mut,
        token(mint = wsol_mint, authority = owner, token_program = token_program),
    )]
    pub sender_wsol_token_account: Account<Token>,
    #[account(mut)]
    pub counter_account: UncheckedAccount,
}

#[inline(always)]
fn handle_transfer_hook(
    accounts: &mut TransferHookAccountConstraints,
    amount: u64,
    delegate_bump: u8,
) -> Result<(), ProgramError> {
    let mint_view = accounts.mint.to_account_view();
    let mint_address = mint_view.address();

    // Fail unless the Token Extensions program is running this hook for a
    // transfer out of `source_token`.
    check_is_transferring(
        accounts.source_token.to_account_view(),
        mint_address,
        accounts.owner.to_account_view().address(),
    )?;
    // Fail if the token being transferred uses some other program as its hook.
    check_mint_uses_this_hook(mint_view)?;
    check_is_token_account_of(accounts.destination_token.to_account_view(), mint_address)?;

    let (meta_list_pda, _) = quasar_lang::pda::try_find_program_address(
        &[b"extra-account-metas", mint_address.as_ref()],
        &crate::ID,
    )?;
    if accounts.extra_account_meta_list.to_account_view().address() != &meta_list_pda {
        return Err(ProgramError::InvalidSeeds);
    }

    if amount > 50 {
        log("The amount is too big");
    }

    // The counter is this token's `counter` account. The hook writes to it,
    // so any other account of this program passed here, such as a mint's
    // ExtraAccountMetaList, would have its bytes overwritten.
    let (counter_pda, _) = quasar_lang::pda::try_find_program_address(
        &[b"counter", mint_address.as_ref()],
        &crate::ID,
    )?;
    let counter_view = accounts.counter_account.to_account_view();
    if counter_view.address() != &counter_pda {
        return Err(ProgramError::InvalidSeeds);
    }
    if !counter_view.owned_by(&crate::ID) {
        return Err(ProgramError::IllegalOwner);
    }

    {
        let view = unsafe {
            &mut *(&mut accounts.counter_account as *mut UncheckedAccount as *mut AccountView)
        };
        let mut data = view.try_borrow_mut()?;

        if data.len() < 16 {
            return Err(ProgramError::AccountDataTooSmall);
        }

        let mut counter_bytes = [0u8; 8];
        counter_bytes.copy_from_slice(&data[8..16]);
        let new_counter = u64::from_le_bytes(counter_bytes)
            .checked_add(1)
            .ok_or(TransferError::CounterOverflow)?;
        data[8..16].copy_from_slice(&new_counter.to_le_bytes());
    }

    // Charge the fee: move `amount` of wrapped SOL from the sender's token
    // account to the delegate's. The sender approved the delegate to spend
    // their wrapped SOL, and the hook signs as the delegate.
    let delegate_bump_bytes = [delegate_bump];
    let delegate_seeds = [
        Seed::from(b"delegate" as &[u8]),
        Seed::from(&delegate_bump_bytes as &[u8]),
    ];
    accounts
        .token_program
        .transfer_checked(
            &accounts.sender_wsol_token_account,
            &accounts.wsol_mint,
            &accounts.delegate_wsol_token_account,
            &accounts.delegate,
            amount,
            accounts.wsol_mint.decimals(),
        )
        .invoke_signed(&delegate_seeds)?;

    log("Transfer cost hook: fee charged and transfer counted");
    Ok(())
}

// ---------------------------------------------------------------------------
// Only the Token Extensions program, during a transfer, may run the hook
// ---------------------------------------------------------------------------

/// Errors with the same codes as the Anchor versions of this program.
#[error_code]
pub enum TransferError {
    /// The source token account is not in the middle of a transfer.
    IsNotCurrentlyTransferring = 6001,
    /// The mint's transfer hook is not this program.
    MintDoesNotUseThisHook = 6002,
    /// The transfer counter would overflow.
    CounterOverflow = 6003,
}

/// The Token Extensions program, which owns every token account it runs this
/// hook for.
const TOKEN_EXTENSIONS_PROGRAM_ID: Address =
    address!("TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb");

/// Layout of a Token Extensions token account: the mint's address, the
/// owner's address, and the rest of the 165 base bytes; one byte saying the
/// account is a token account; then the extensions, each a 2-byte type, a
/// 2-byte length and its data.
const TOKEN_ACCOUNT_MINT_END: usize = 32;
const TOKEN_ACCOUNT_OWNER_END: usize = 64;
const TOKEN_ACCOUNT_BASE_LENGTH: usize = 165;
const ACCOUNT_TYPE_MINT: u8 = 1;
const ACCOUNT_TYPE_TOKEN_ACCOUNT: u8 = 2;
const EXTENSION_HEADER_LENGTH: usize = 4;
/// The extension of a mint that has a transfer hook: the address that may
/// change the hook, then the address of the hook program.
const TRANSFER_HOOK_EXTENSION: u16 = 14;
const TRANSFER_HOOK_PROGRAM_ID_START: usize = 32;
const TRANSFER_HOOK_EXTENSION_LENGTH: usize = 64;
/// The extension every account of a token with a transfer hook carries. Its
/// one byte is 1 only while the Token Extensions program is moving tokens out
/// of or into the account.
const TRANSFER_HOOK_ACCOUNT_EXTENSION: u16 = 15;

/// Fail unless `source_token` is a token account of `mint`, owned by `owner`,
/// that the Token Extensions program is transferring from right now.
///
/// Anyone can send this program a transfer hook instruction. Without this
/// check a direct call would charge the sender for a transfer that never
/// happened.
fn check_is_transferring(
    source_token: &AccountView,
    mint: &Address,
    owner: &Address,
) -> Result<(), ProgramError> {
    if !source_token.owned_by(&TOKEN_EXTENSIONS_PROGRAM_ID) {
        return Err(ProgramError::IllegalOwner);
    }
    let data = source_token.try_borrow()?;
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

/// Fail unless `mint` is a Token Extensions mint whose transfer hook is this
/// program.
///
/// The `transferring` flag on a token account says the Token Extensions
/// program is calling a transfer hook, but not which one. The mint names its
/// hook program, so requiring that to be this program means the flag was set
/// for a call into this hook, with accounts the Token Extensions program
/// chose. Without it, the hook program of any other mint could call this one
/// while its own transfer is running and charge a wallet that never sent
/// this token.
fn check_mint_uses_this_hook(mint: &AccountView) -> Result<(), ProgramError> {
    if !mint.owned_by(&TOKEN_EXTENSIONS_PROGRAM_ID) {
        return Err(ProgramError::IllegalOwner);
    }
    let data = mint.try_borrow()?;
    // A mint with extensions is padded to the length of a token account, so
    // its account type byte and extensions are at the same offsets.
    if data.len() <= TOKEN_ACCOUNT_BASE_LENGTH
        || data[TOKEN_ACCOUNT_BASE_LENGTH] != ACCOUNT_TYPE_MINT
    {
        return Err(TransferError::MintDoesNotUseThisHook.into());
    }

    let mut offset = TOKEN_ACCOUNT_BASE_LENGTH + 1;
    while offset + EXTENSION_HEADER_LENGTH <= data.len() {
        let extension_type = u16::from_le_bytes([data[offset], data[offset + 1]]);
        let length = u16::from_le_bytes([data[offset + 2], data[offset + 3]]) as usize;
        let start = offset + EXTENSION_HEADER_LENGTH;
        if start + length > data.len() {
            break;
        }
        if extension_type == TRANSFER_HOOK_EXTENSION {
            if length >= TRANSFER_HOOK_EXTENSION_LENGTH
                && &data
                    [start + TRANSFER_HOOK_PROGRAM_ID_START..start + TRANSFER_HOOK_EXTENSION_LENGTH]
                    == crate::ID.as_ref()
            {
                return Ok(());
            }
            break;
        }
        offset = start + length;
    }

    Err(TransferError::MintDoesNotUseThisHook.into())
}

/// Fail unless `token_account` is a Token Extensions token account of `mint`.
fn check_is_token_account_of(
    token_account: &AccountView,
    mint: &Address,
) -> Result<(), ProgramError> {
    if !token_account.owned_by(&TOKEN_EXTENSIONS_PROGRAM_ID) {
        return Err(ProgramError::IllegalOwner);
    }
    let data = token_account.try_borrow()?;
    if data.len() <= TOKEN_ACCOUNT_BASE_LENGTH
        || data[TOKEN_ACCOUNT_BASE_LENGTH] != ACCOUNT_TYPE_TOKEN_ACCOUNT
        || &data[..TOKEN_ACCOUNT_MINT_END] != mint.as_ref()
    {
        return Err(ProgramError::InvalidAccountData);
    }
    Ok(())
}
