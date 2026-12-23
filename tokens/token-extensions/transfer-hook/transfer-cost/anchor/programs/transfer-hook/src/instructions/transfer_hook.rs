use anchor_lang::prelude::*;
use anchor_spl::{
    associated_token::AssociatedToken,
    token::{self, Token},
    token_interface::{transfer_checked, Mint, TokenAccount, TransferChecked},
};

use crate::{
    check_is_transferring, check_mint_uses_this_hook, CounterAccount, TransferError, WSOL_MINT,
};

// Order of accounts matters for this struct.
// The first 4 accounts are the accounts required for token transfer (source, mint, destination, owner)
// Remaining accounts are the extra accounts required from the ExtraAccountMetaList account
// These accounts are provided via CPI to this program from the token2022 program
#[derive(Accounts)]
pub struct TransferHookAccountConstraints {
    #[account(token::mint = mint, token::authority = owner)]
    pub source_token: InterfaceAccount<TokenAccount>,
    pub mint: InterfaceAccount<Mint>,
    #[account(token::mint = mint)]
    pub destination_token: InterfaceAccount<TokenAccount>,
    /// CHECK: source token account owner, can be SystemAccount or PDA owned by another program
    pub owner: UncheckedAccount,
    /// CHECK: ExtraAccountMetaList Account,
    #[account(seeds = [b"extra-account-metas", mint.address().as_ref()], bump)]
    pub extra_account_meta_list: UncheckedAccount,
    // The fee is charged in wrapped SOL and in no other token.
    #[account(address = WSOL_MINT @ TransferError::FeeTokenIsNotWrappedSol)]
    pub wsol_mint: InterfaceAccount<Mint>,
    pub token_program: Program<Token>,
    pub associated_token_program: Program<AssociatedToken>,
    #[account(
        mut,
        seeds = [b"delegate"],
        bump
    )]
    pub delegate: SystemAccount,
    #[account(
        mut,
        token::mint = wsol_mint,
        token::authority = delegate,
    )]
    pub delegate_wsol_token_account: InterfaceAccount<TokenAccount>,
    #[account(
        mut,
        token::mint = wsol_mint,
        token::authority = owner,
    )]
    pub sender_wsol_token_account: InterfaceAccount<TokenAccount>,
    #[account(mut, seeds = [b"counter", mint.address().as_ref()], bump = counter_account.bump)]
    pub counter_account: BorshAccount<CounterAccount>,
}

pub fn handler(context: &mut Context<TransferHookAccountConstraints>, amount: u64) -> Result<()> {
    // Fail this instruction if it is not called from within a transfer hook
    check_is_transferring(context)?;
    // Fail if the token being transferred uses some other program as its hook
    check_mint_uses_this_hook(context)?;

    if amount > 50 {
        msg!("The amount is too big {0}", amount);
    }

    context.accounts.counter_account.counter = context
        .accounts
        .counter_account
        .counter
        .checked_add(1)
        .ok_or(TransferError::CounterOverflow)?;

    msg!(
        "This token has been transferred {0} times",
        context.accounts.counter_account.counter
    );

    // Read through the AccountView: these accounts are not declared `mut`, and
    // asking a read-only account for a writable handle panics.
    msg!(
        "Is writable mint {0}",
        context.accounts.mint.account().is_writable()
    );
    msg!(
        "Is destination mint {0}",
        context.accounts.destination_token.account().is_writable()
    );
    msg!(
        "Is source mint {0}",
        context.accounts.source_token.account().is_writable()
    );

    let signer_seeds: &[&[&[u8]]] = &[&[b"delegate", &[context.bumps.delegate]]];

    // Transfer WSOL from sender to delegate token account using delegate PDA
    // transfer lamports amount equal to token transfer amount
    transfer_checked(
        CpiContext::<_, 4>::new(
            context.accounts.token_program.address(),
            TransferChecked {
                from: context.accounts.sender_wsol_token_account.cpi_handle_mut(),
                mint: context.accounts.wsol_mint.cpi_handle(),
                to: context
                    .accounts
                    .delegate_wsol_token_account
                    .cpi_handle_mut(),
                authority: context.accounts.delegate.cpi_handle(),
            },
        )
        .with_signer(signer_seeds),
        amount,
        context.accounts.wsol_mint.decimals(),
    )?;
    Ok(())
}
