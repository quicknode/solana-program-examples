use {
    crate::{
        instructions::shared::{err, error, market_signer},
        state::Market,
        token_calls::transfer_checked,
    },
    quasar_lang::prelude::*,
    quasar_spl::prelude::*,
};

#[derive(Accounts)]
pub struct WithdrawInventory {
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

/// The operator takes inventory back out — up to every token in both vaults,
/// at any time. There are no liquidity-provider shares because there are no
/// liquidity providers: the capital is the firm's own, so its exit needs no
/// waterfall, no share burn, and no pro-rata math.
#[inline(always)]
pub fn handle_withdraw_inventory(
    accounts: &mut WithdrawInventory,
    base_amount: u64,
    quote_amount: u64,
) -> Result<()> {
    if base_amount == 0 && quote_amount == 0 {
        return Err(err(error::ZERO_AMOUNT));
    }
    if base_amount > accounts.base_vault.amount() {
        return Err(err(error::INSUFFICIENT_INVENTORY));
    }
    if quote_amount > accounts.quote_vault.amount() {
        return Err(err(error::INSUFFICIENT_INVENTORY));
    }

    // The market owns both vaults and signs the withdrawal with its own seeds.
    let market_id = accounts.market.market_id();
    let signer = market_signer(
        accounts.market.base_mint(),
        accounts.market.quote_mint(),
        accounts.market.operator(),
        &market_id,
        accounts.market.bump(),
    );

    if base_amount > 0 {
        let decimals = accounts.base_mint.decimals();
        transfer_checked(
            &accounts.token_program,
            &mut accounts.base_vault,
            &accounts.base_mint,
            &mut accounts.operator_base,
            &accounts.market,
            base_amount,
            decimals,
        )
        .invoke_signed(&signer)?;
    }

    if quote_amount > 0 {
        let decimals = accounts.quote_mint.decimals();
        transfer_checked(
            &accounts.token_program,
            &mut accounts.quote_vault,
            &accounts.quote_mint,
            &mut accounts.operator_quote,
            &accounts.market,
            quote_amount,
            decimals,
        )
        .invoke_signed(&signer)?;
    }

    Ok(())
}
