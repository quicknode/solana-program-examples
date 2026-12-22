#![no_std]

use {
    quasar_lang::{
        cpi::{Cpi, CpiAccount},
        prelude::*,
    },
    quasar_spl::prelude::*,
};

declare_id!("FYPkt5VWMvtyWZDMGCwoKFkE3wXTzphicTpnNGuHWVbD");

/// User account storing the Solana authority and linked Ethereum address.
#[account(discriminator = 1)]
pub struct UserAccount {
    pub authority: Address,
    pub ethereum_address: [u8; 20],
    /// Strictly increasing counter committed into every signed transfer
    /// authorization, so each Ethereum signature executes exactly once.
    pub nonce: u64,
}

/// Marker carrying the seeds for the per-user PDA: just the user account
/// address (no string prefix). A field checks it with
/// `Pda<UncheckedAccount, UserPda>` and `seeds(user_account)`.
#[derive(Seeds)]
#[seeds(b"", user_account: Address)]
pub struct UserPda;

/// Errors, numbered from 6000 as in the Anchor variant.
#[error_code]
pub enum ExternalDelegateError {
    #[msg("the Ethereum signature does not authorize this transfer")]
    InvalidSignature,
    #[msg("the user account's nonce cannot grow further")]
    NonceOverflow,
}

/// The Ethereum address to link.
#[derive(InstructionData)]
pub struct EthereumAddress {
    pub ethereum_address: [u8; 20],
}

/// A transfer authorized by an Ethereum signature: `r || s || recovery id`.
#[derive(InstructionData)]
pub struct SignedTransfer {
    pub amount: u64,
    pub signature: [u8; 65],
}

/// A transfer authorized by the Solana authority.
#[derive(InstructionData)]
pub struct Amount {
    pub amount: u64,
}

/// External delegate token master: allows transfers authorised either by
/// the Solana authority or by an Ethereum signature (secp256k1).
#[program]
mod quasar_external_delegate_token_master {
    use super::*;

    /// Initialize a user account with zero Ethereum address.
    #[instruction(0)]
    pub fn initialize(mut ctx: Ctx<InitializeAccountConstraints>) -> Result<()> {
        handle_initialize(&mut ctx.accounts)
    }

    /// Set the Ethereum address for signature verification.
    #[instruction(1)]
    pub fn set_ethereum_address(
        mut ctx: Ctx<SetEthereumAddressAccountConstraints, EthereumAddress>,
    ) -> Result<()> {
        let ethereum_address = ctx.data.ethereum_address;
        handle_set_ethereum_address(&mut ctx.accounts, ethereum_address)
    }

    /// Transfer tokens using an Ethereum signature for authorisation.
    #[instruction(2)]
    pub fn transfer_tokens(
        mut ctx: Ctx<TransferTokensAccountConstraints, SignedTransfer>,
    ) -> Result<()> {
        let SignedTransfer { amount, signature } = ctx.data;
        handle_transfer_tokens(&mut ctx.accounts, amount, &signature)
    }

    /// Transfer tokens using the Solana authority directly.
    #[instruction(3)]
    pub fn authority_transfer(
        mut ctx: Ctx<AuthorityTransferAccountConstraints, Amount>,
    ) -> Result<()> {
        let amount = ctx.data.amount;
        handle_authority_transfer(&mut ctx.accounts, amount)
    }
}

// ---------------------------------------------------------------------------
// Instruction accounts
// ---------------------------------------------------------------------------

#[derive(Accounts)]
pub struct InitializeAccountConstraints {
    #[account(init(payer = authority))]
    pub user_account: Account<UserAccount>,
    #[account(mut)]
    pub authority: Signer,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
fn handle_initialize(accounts: &mut InitializeAccountConstraints) -> Result<()> {
    accounts.user_account.set_inner(&UserAccount {
        authority: *accounts.authority.address(),
        ethereum_address: [0u8; 20],
        nonce: 0,
    })?;
    Ok(())
}

#[derive(Accounts)]
pub struct SetEthereumAddressAccountConstraints {
    #[account(mut)]
    pub user_account: Account<UserAccount>,
    pub authority: Signer,
}

/// Fails unless `authority` is the user account's stored authority.
fn require_authority(user_account: &Account<UserAccount>, authority: &Signer) -> Result<()> {
    if user_account.authority() != authority.address() {
        return Err(ProgramError::MissingRequiredSignature);
    }
    Ok(())
}

#[inline(always)]
fn handle_set_ethereum_address(
    accounts: &mut SetEthereumAddressAccountConstraints,
    ethereum_address: [u8; 20],
) -> Result<()> {
    require_authority(&accounts.user_account, &accounts.authority)?;
    accounts
        .user_account
        .set_ethereum_address(&ethereum_address)?;
    Ok(())
}

// Token accounts and mints are `InterfaceAccount`s, not `Account`s: Quasar
// 0.2.0's IDL build cannot describe the classic layout's `COption` fields,
// so `Account<Mint>` fails `quasar build`. `Program<Token>` still limits
// every call to classic SPL Token, which refuses Token-2022 accounts.
#[derive(Accounts)]
pub struct TransferTokensAccountConstraints {
    #[account(mut)]
    pub user_account: Account<UserAccount>,
    pub authority: Signer,
    pub mint: InterfaceAccount<Mint>,
    #[account(mut)]
    pub user_token_account: InterfaceAccount<TokenAccount>,
    #[account(mut)]
    pub recipient_token_account: InterfaceAccount<TokenAccount>,
    /// PDA derived from user_account address.
    #[account(seeds(user_account))]
    pub user_pda: Pda<UncheckedAccount, UserPda>,
    pub token_program: Program<Token>,
}

#[inline(always)]
fn handle_transfer_tokens(
    accounts: &mut TransferTokensAccountConstraints,
    amount: u64,
    signature: &[u8; 65],
) -> Result<()> {
    // The Ethereum signature supplements the Solana-side authority check;
    // it does not replace it.
    require_authority(&accounts.user_account, &accounts.authority)?;

    // Rebuild the authorized message onchain so the signature commits to
    // this exact transfer (amount, recipient, and the current nonce).
    let nonce = accounts.user_account.nonce();
    let message = build_transfer_authorization_message(
        accounts.user_account.address(),
        amount,
        accounts.recipient_token_account.address(),
        nonce,
    );

    if !verify_ethereum_signature(
        accounts.user_account.ethereum_address(),
        &message,
        signature,
    ) {
        return Err(ExternalDelegateError::InvalidSignature.into());
    }

    // Consume the nonce, so this signature can never authorize a second
    // execution.
    let next_nonce = nonce
        .checked_add(1)
        .ok_or(ExternalDelegateError::NonceOverflow)?;
    accounts.user_account.set_nonce(next_nonce)?;

    transfer_checked(
        &accounts.token_program,
        &mut accounts.user_token_account,
        &accounts.mint,
        &mut accounts.recipient_token_account,
        &accounts.user_pda,
        accounts.user_account.address(),
        amount,
    )
}

#[derive(Accounts)]
pub struct AuthorityTransferAccountConstraints {
    pub user_account: Account<UserAccount>,
    pub authority: Signer,
    pub mint: InterfaceAccount<Mint>,
    #[account(mut)]
    pub user_token_account: InterfaceAccount<TokenAccount>,
    #[account(mut)]
    pub recipient_token_account: InterfaceAccount<TokenAccount>,
    /// PDA derived from user_account address.
    #[account(seeds(user_account))]
    pub user_pda: Pda<UncheckedAccount, UserPda>,
    pub token_program: Program<Token>,
}

#[inline(always)]
fn handle_authority_transfer(
    accounts: &mut AuthorityTransferAccountConstraints,
    amount: u64,
) -> Result<()> {
    require_authority(&accounts.user_account, &accounts.authority)?;

    transfer_checked(
        &accounts.token_program,
        &mut accounts.user_token_account,
        &accounts.mint,
        &mut accounts.recipient_token_account,
        &accounts.user_pda,
        accounts.user_account.address(),
        amount,
    )
}

/// SPL Token `TransferChecked`.
const TRANSFER_CHECKED: u8 = 12;

/// Moves `amount` from `from` to `to`, signed by the user PDA. Quasar 0.2.0's
/// `quasar_spl::token` has no `transfer_checked`, so the call is built here
/// with the SPL Token layout: the tag, the amount, then the mint's decimals.
fn transfer_checked(
    token_program: &Program<Token>,
    from: &mut InterfaceAccount<TokenAccount>,
    mint: &InterfaceAccount<Mint>,
    to: &mut InterfaceAccount<TokenAccount>,
    user_pda: &Pda<UncheckedAccount, UserPda>,
    user_account: &Address,
    amount: u64,
) -> Result<()> {
    let mut data = [0u8; 10];
    data[0] = TRANSFER_CHECKED;
    data[1..9].copy_from_slice(&amount.to_le_bytes());
    data[9] = mint.decimals();
    let signer = UserPda::seeds(user_account).with_bump(user_pda.bump());
    Cpi::new(
        token_program,
        [
            CpiAccount::writable(from),
            CpiAccount::readonly(mint),
            CpiAccount::writable(to),
            CpiAccount::readonly(user_pda).signer(),
        ],
        data,
    )
    .invoke_signed(&signer)
}

// ---------------------------------------------------------------------------
// Transfer authorization message
// ---------------------------------------------------------------------------

/// Byte length of the transfer authorization preimage: program id, user
/// account, amount, recipient token account, nonce.
const TRANSFER_AUTHORIZATION_PREIMAGE_LEN: usize =
    core::mem::size_of::<Address>() * 3 + core::mem::size_of::<u64>() * 2;

/// Reconstructs the message a delegate must sign to authorize one transfer:
/// keccak256(program id || user account || amount LE || recipient token account || nonce LE).
///
/// Because the hash commits to every transfer parameter plus the user
/// account's stored nonce, a signature is valid for exactly one
/// (amount, recipient, nonce) execution and cannot be replayed.
fn build_transfer_authorization_message(
    user_account: &Address,
    amount: u64,
    recipient_token_account: &Address,
    nonce: u64,
) -> [u8; 32] {
    let amount_bytes = amount.to_le_bytes();
    let nonce_bytes = nonce.to_le_bytes();
    let parts: [&[u8]; 5] = [
        ID.as_ref(),
        user_account.as_ref(),
        &amount_bytes,
        recipient_token_account.as_ref(),
        &nonce_bytes,
    ];

    let mut preimage = [0u8; TRANSFER_AUTHORIZATION_PREIMAGE_LEN];
    let mut offset = 0usize;
    for part in parts {
        preimage[offset..offset + part.len()].copy_from_slice(part);
        offset += part.len();
    }
    keccak256(&preimage)
}

// ---------------------------------------------------------------------------
// Ethereum signature verification
// ---------------------------------------------------------------------------

fn keccak256(data: &[u8]) -> [u8; 32] {
    solana_keccak_hasher::hash(data).to_bytes()
}

fn verify_ethereum_signature(
    ethereum_address: &[u8; 20],
    message: &[u8; 32],
    signature: &[u8; 65],
) -> bool {
    let recovery_id = signature[64];

    // The recovered key is the 64-byte uncompressed public key, without the
    // leading `0x04` byte.
    match solana_secp256k1_recover::secp256k1_recover(message, recovery_id, &signature[..64]) {
        Ok(public_key) => {
            // Ethereum address = last 20 bytes of keccak256(public_key).
            let hash = keccak256(&public_key.to_bytes());
            hash[12..] == ethereum_address[..]
        }
        Err(_) => false,
    }
}
