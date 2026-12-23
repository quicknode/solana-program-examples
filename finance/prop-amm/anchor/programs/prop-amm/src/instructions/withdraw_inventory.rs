use anchor_lang::prelude::*;
use anchor_spl::token_interface::{
    transfer_checked, Mint, TokenAccount, TokenInterface, TransferChecked,
};

use crate::constants::{BASE_VAULT_SEED, MARKET_SEED, QUOTE_VAULT_SEED};
use crate::errors::PropAmmError;
use crate::state::Market;

/// The operator takes inventory back out — up to every token in both vaults,
/// at any time, with nobody's permission. This is the property that separates
/// a prop AMM from the pooled venues earlier in the companion repository:
/// there are no liquidity-provider shares because there are no liquidity
/// providers. The capital being quoted is the firm's own, so its exit needs no
/// waterfall, no share burn, and no pro-rata math.
pub fn handle_withdraw_inventory(
    context: &mut Context<WithdrawInventoryAccountConstraints>,
    base_amount: u64,
    quote_amount: u64,
) -> Result<()> {
    require!(
        base_amount > 0 || quote_amount > 0,
        PropAmmError::ZeroAmount
    );
    require!(
        base_amount <= context.accounts.base_vault.amount(),
        PropAmmError::InsufficientInventory
    );
    require!(
        quote_amount <= context.accounts.quote_vault.amount(),
        PropAmmError::InsufficientInventory
    );

    // The market owns both vaults and signs the withdrawal with its own seeds.
    let market = &context.accounts.market;
    let market_id_bytes = market.market_id.to_le_bytes();
    let market_bump = [market.bump];
    let market_seeds: &[&[u8]] = &[
        MARKET_SEED,
        market.base_mint.as_ref(),
        market.quote_mint.as_ref(),
        market.operator.as_ref(),
        &market_id_bytes,
        &market_bump,
    ];

    if base_amount > 0 {
        transfer_checked(
            CpiContext::<_, 4>::new_with_signer(
                context.accounts.token_program.address(),
                TransferChecked {
                    from: context.accounts.base_vault.to_cpi_handle_mut(),
                    mint: context.accounts.base_mint.to_cpi_handle(),
                    to: context.accounts.operator_base.to_cpi_handle_mut(),
                    authority: context.accounts.market.cpi_handle(),
                },
                &[market_seeds],
            ),
            base_amount,
            context.accounts.base_mint.decimals(),
        )?;
    }

    if quote_amount > 0 {
        transfer_checked(
            CpiContext::<_, 4>::new_with_signer(
                context.accounts.token_program.address(),
                TransferChecked {
                    from: context.accounts.quote_vault.to_cpi_handle_mut(),
                    mint: context.accounts.quote_mint.to_cpi_handle(),
                    to: context.accounts.operator_quote.to_cpi_handle_mut(),
                    authority: context.accounts.market.cpi_handle(),
                },
                &[market_seeds],
            ),
            quote_amount,
            context.accounts.quote_mint.decimals(),
        )?;
    }

    Ok(())
}

#[derive(Accounts)]
pub struct WithdrawInventoryAccountConstraints {
    #[account(mut, address = market.operator)]
    pub operator: Signer,

    #[account(
        seeds = [
            MARKET_SEED,
            market.base_mint.as_ref(),
            market.quote_mint.as_ref(),
            market.operator.as_ref(),
            market.market_id.to_le_bytes(),
        ],
        bump = market.bump,
    )]
    pub market: BorshAccount<Market>,

    #[account(address = market.base_mint)]
    pub base_mint: InterfaceAccount<Mint>,

    #[account(address = market.quote_mint)]
    pub quote_mint: InterfaceAccount<Mint>,

    #[account(
        mut,
        seeds = [BASE_VAULT_SEED, market.address().as_ref()],
        bump,
        address = market.base_vault,
    )]
    pub base_vault: InterfaceAccount<TokenAccount>,

    #[account(
        mut,
        seeds = [QUOTE_VAULT_SEED, market.address().as_ref()],
        bump,
        address = market.quote_vault,
    )]
    pub quote_vault: InterfaceAccount<TokenAccount>,

    #[account(
        mut,
        associated_token::mint = base_mint,
        associated_token::authority = operator,
        associated_token::token_program = token_program,
    )]
    pub operator_base: InterfaceAccount<TokenAccount>,

    #[account(
        mut,
        associated_token::mint = quote_mint,
        associated_token::authority = operator,
        associated_token::token_program = token_program,
    )]
    pub operator_quote: InterfaceAccount<TokenAccount>,

    pub token_program: Interface<TokenInterface>,
}
