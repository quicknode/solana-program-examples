#![no_std]

use quasar_lang::prelude::*;
use quasar_spl::prelude::*;

declare_id!("nHi9DdNjuupjQ3c8AJU9sChB5gLbZvTLsJQouY4hU67");

/// How many minor units (the raw integer the token program operates on) to
/// mint or transfer. No scaling happens onchain.
#[derive(InstructionData)]
pub struct Amount {
    pub amount: u64,
}

/// Demonstrates minting tokens and transferring them between accounts.
///
/// The Anchor variant also creates Metaplex metadata for the mint; this
/// variant focuses on the core token operations - minting and transferring -
/// and leaves metadata out.
#[program]
mod quasar_transfer_tokens {
    use super::*;

    /// Mint `amount` minor units to a recipient's token account.
    #[instruction(0)]
    pub fn mint_tokens(mut ctx: Ctx<MintTokensAccountConstraints, Amount>) -> Result<()> {
        let amount = ctx.data.amount;
        handle_mint_tokens(&mut ctx.accounts, amount)
    }

    /// Transfer `amount` minor units from sender to recipient.
    #[instruction(1)]
    pub fn transfer_tokens(mut ctx: Ctx<TransferTokensAccountConstraints, Amount>) -> Result<()> {
        let amount = ctx.data.amount;
        handle_transfer_tokens(&mut ctx.accounts, amount)
    }
}

/// Accounts for minting tokens to a recipient.
// Token accounts and mints are `InterfaceAccount`s, not `Account`s: Quasar
// 0.2.0's IDL build cannot describe the classic layout's `COption` fields,
// so `Account<Mint>` fails `quasar build`. `Program<Token>` still limits
// every call to classic SPL Token, which refuses Token-2022 accounts.
#[derive(Accounts)]
pub struct MintTokensAccountConstraints {
    #[account(mut)]
    pub mint_authority: Signer,
    #[account(mut)]
    pub mint: InterfaceAccount<Mint>,
    /// The recipient's token account. Must already exist.
    #[account(mut)]
    pub recipient_token_account: InterfaceAccount<TokenAccount>,
    pub token_program: Program<Token>,
}

#[inline(always)]
fn handle_mint_tokens(accounts: &mut MintTokensAccountConstraints, amount: u64) -> Result<()> {
    token::mint_to(
        &accounts.token_program,
        &mut accounts.mint,
        &mut accounts.recipient_token_account,
        &accounts.mint_authority,
        amount,
    )
    .invoke()
}

/// Accounts for transferring tokens between two token accounts.
#[derive(Accounts)]
pub struct TransferTokensAccountConstraints {
    #[account(mut)]
    pub sender: Signer,
    #[account(mut)]
    pub sender_token_account: InterfaceAccount<TokenAccount>,
    #[account(mut)]
    pub recipient_token_account: InterfaceAccount<TokenAccount>,
    pub token_program: Program<Token>,
}

#[inline(always)]
fn handle_transfer_tokens(
    accounts: &mut TransferTokensAccountConstraints,
    amount: u64,
) -> Result<()> {
    token::transfer(
        &accounts.token_program,
        &mut accounts.sender_token_account,
        &mut accounts.recipient_token_account,
        &accounts.sender,
        amount,
    )
    .invoke()
}
