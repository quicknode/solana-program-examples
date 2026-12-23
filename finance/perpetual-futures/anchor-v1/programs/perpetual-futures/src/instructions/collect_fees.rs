use anchor_lang::prelude::*;
use anchor_spl::{
    associated_token::AssociatedToken,
    token_interface::{transfer_checked, Mint, TokenAccount, TokenInterface, TransferChecked},
};

use crate::constants::{POOL_SEED, VAULT_SEED};
use crate::errors::PerpError;
use crate::state::Pool;

pub fn handle_collect_fees(context: Context<CollectFeesAccountConstraints>) -> Result<()> {
    let pool = &mut context.accounts.pool;
    let amount = pool.program_fees;
    require!(amount > 0, PerpError::NothingToClaim);

    // Effects before interaction: zero the balance, then transfer.
    pool.program_fees = 0;

    // The pool signs the CPI below with its own seeds.
    let pool_id_bytes = pool.pool_id.to_le_bytes();
    let pool_seeds: &[&[u8]] = &[
        POOL_SEED,
        pool.collateral_mint.as_ref(),
        pool.oracle_feed.as_ref(),
        pool.authority.as_ref(),
        &pool_id_bytes,
        &[pool.bump],
    ];
    transfer_checked(
        CpiContext::new_with_signer(
            context.accounts.token_program.key(),
            TransferChecked {
                from: context.accounts.custody_vault.to_account_info(),
                mint: context.accounts.collateral_mint.to_account_info(),
                to: context.accounts.authority_collateral.to_account_info(),
                authority: pool.to_account_info(),
            },
            &[pool_seeds],
        ),
        amount,
        context.accounts.collateral_mint.decimals,
    )?;

    Ok(())
}

#[derive(Accounts)]
pub struct CollectFeesAccountConstraints<'info> {
    #[account(mut)]
    pub authority: Signer<'info>,

    #[account(
        mut,
        seeds = [
            POOL_SEED,
            pool.collateral_mint.as_ref(),
            pool.oracle_feed.as_ref(),
            pool.authority.as_ref(),
            &pool.pool_id.to_le_bytes(),
        ],
        bump = pool.bump,
        has_one = authority,
        has_one = collateral_mint,
        has_one = custody_vault,
    )]
    pub pool: Box<Account<'info, Pool>>,

    pub collateral_mint: Box<InterfaceAccount<'info, Mint>>,

    #[account(
        mut,
        seeds = [VAULT_SEED, pool.key().as_ref()],
        bump,
    )]
    pub custody_vault: Box<InterfaceAccount<'info, TokenAccount>>,

    #[account(
        init_if_needed,
        payer = authority,
        associated_token::mint = collateral_mint,
        associated_token::authority = authority,
        associated_token::token_program = token_program,
    )]
    pub authority_collateral: Box<InterfaceAccount<'info, TokenAccount>>,

    pub token_program: Interface<'info, TokenInterface>,
    pub associated_token_program: Program<'info, AssociatedToken>,
    pub system_program: Program<'info, System>,
}
