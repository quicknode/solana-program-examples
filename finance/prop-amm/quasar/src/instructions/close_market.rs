use {
    crate::{
        instructions::shared::{err, error, market_signer},
        state::Market,
    },
    quasar_lang::prelude::*,
    quasar_spl::prelude::*,
};

#[derive(Accounts)]
pub struct CloseMarket {
    #[account(mut)]
    pub operator: Signer,
    #[account(
        mut,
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
        close(to = operator),
    )]
    pub market: Pda<Account<Market>>,
    pub base_mint: InterfaceAccount<Mint>,
    pub quote_mint: InterfaceAccount<Mint>,
    #[account(mut)]
    pub base_vault: InterfaceAccount<TokenAccount>,
    #[account(mut)]
    pub quote_vault: InterfaceAccount<TokenAccount>,
    pub token_program: Program<Token>,
}

/// The operator shuts the market down and takes back the rent it paid for the
/// market account and its two vaults.
///
/// Only the operator can close, through the same `has_one(operator)`
/// constraint that guards `withdraw_inventory`. Both vaults must be empty: the
/// tokens in them are the operator's inventory, and closing a token account
/// that still holds tokens fails, so the handler refuses with
/// `INVENTORY_NOT_EMPTY` and the operator withdraws first. That includes any
/// tokens someone transferred straight into a vault; they are inventory like
/// the rest, and `withdraw_inventory` pays them out. The market account then
/// closes through its `close(to = operator)` constraint, so all three rents
/// go back to the operator.
#[inline(always)]
pub fn handle_close_market(mut accounts: CloseMarket) -> Result<()> {
    if accounts.base_vault.amount() != 0 || accounts.quote_vault.amount() != 0 {
        return Err(err(error::INVENTORY_NOT_EMPTY));
    }

    // The market owns both vaults and signs their closure with its own seeds.
    let market_id = accounts.market.market_id();
    let signer = market_signer(
        accounts.market.base_mint(),
        accounts.market.quote_mint(),
        accounts.market.operator(),
        &market_id,
        accounts.market.bump(),
    );
    token::close_account(
        &accounts.token_program,
        accounts.base_vault,
        &mut accounts.operator,
        &accounts.market,
    )
    .invoke_signed(&signer)?;
    token::close_account(
        &accounts.token_program,
        accounts.quote_vault,
        &mut accounts.operator,
        &accounts.market,
    )
    .invoke_signed(&signer)?;

    Ok(())
}
