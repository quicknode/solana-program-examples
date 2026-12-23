use {
    crate::{
        instructions::shared::{err, error},
        state::Market,
        token_calls::transfer_checked,
    },
    quasar_lang::prelude::*,
    quasar_spl::prelude::*,
};

#[derive(Accounts)]
pub struct DepositInventory {
    // `has_one(operator)` on the market is the whole access control: only the
    // firm's key can stock the market. The vaults are bound to the market by
    // `has_one` too, matching the addresses stored at creation.
    #[account(mut)]
    pub operator: Signer,
    #[account(
        seeds(
            base_mint,
            quote_mint,
            market.operator(),
            market.market_id(),
            bump = market.bump()
        ),
        has_one(operator),
        has_one(base_vault),
        has_one(quote_vault),
    )]
    pub market: Pda<Account<Market>>,
    pub base_mint: InterfaceAccount<Mint>,
    pub quote_mint: InterfaceAccount<Mint>,
    #[account(mut)]
    pub base_vault: InterfaceAccount<TokenAccount>,
    #[account(mut)]
    pub quote_vault: InterfaceAccount<TokenAccount>,
    #[account(mut)]
    pub operator_base: InterfaceAccount<TokenAccount>,
    #[account(mut)]
    pub operator_quote: InterfaceAccount<TokenAccount>,
    pub token_program: Program<Token>,
}

#[inline(always)]
pub fn handle_deposit_inventory(
    accounts: &mut DepositInventory,
    base_amount: u64,
    quote_amount: u64,
) -> Result<()> {
    if base_amount == 0 && quote_amount == 0 {
        return Err(err(error::ZERO_AMOUNT));
    }

    if base_amount > 0 {
        let decimals = accounts.base_mint.decimals();
        transfer_checked(
            &accounts.token_program,
            &mut accounts.operator_base,
            &accounts.base_mint,
            &mut accounts.base_vault,
            &accounts.operator,
            base_amount,
            decimals,
        )
        .invoke()?;
    }

    if quote_amount > 0 {
        let decimals = accounts.quote_mint.decimals();
        transfer_checked(
            &accounts.token_program,
            &mut accounts.operator_quote,
            &accounts.quote_mint,
            &mut accounts.quote_vault,
            &accounts.operator,
            quote_amount,
            decimals,
        )
        .invoke()?;
    }

    Ok(())
}
