use {
    crate::{
        errors::OptionsError,
        instructions::shared::{check_custody, transfer_from_vault},
        state::Market,
    },
    quasar_lang::prelude::*,
    quasar_spl::prelude::*,
};

#[derive(Accounts)]
pub struct CollectFeesAccountConstraints {
    #[account(mut)]
    pub admin: Signer,
    #[account(
        mut,
        seeds(underlying_mint, quote_mint, market.admin(), market.market_id(), bump = market.bump()),
        has_one(admin),
        has_one(underlying_vault),
        has_one(quote_vault),
    )]
    pub market: Pda<Account<Market>>,
    /// CHECK: seed input for the market PDA.
    pub underlying_mint: UncheckedAccount,
    pub quote_mint: InterfaceAccount<Mint>,
    /// Read only, for the custody check: the invariant covers both vaults.
    pub underlying_vault: InterfaceAccount<TokenAccount>,
    #[account(mut)]
    pub quote_vault: InterfaceAccount<TokenAccount>,
    /// Unlike the Anchor sibling, it must already exist.
    #[account(mut)]
    pub admin_quote: InterfaceAccount<TokenAccount>,
    pub token_program: Program<Token>,
}

/// The admin sweeps the fees the venue has earned on premiums. `fees_owed`
/// is the only part of the quote vault the admin can reach.
#[inline(always)]
pub fn handle_collect_fees(accounts: &mut CollectFeesAccountConstraints) -> Result<()> {
    let amount = accounts.market.fees_owed();
    require!(amount > 0, OptionsError::NothingToCollect);

    // Effects before the transfer: zero the balance, then pay it out.
    accounts.market.set_fees_owed(0)?;
    let quote_after = accounts
        .quote_vault
        .amount()
        .checked_sub(amount)
        .ok_or(OptionsError::CustodyInvariantViolated)?;
    check_custody(
        &accounts.market,
        accounts.underlying_vault.amount(),
        quote_after,
    )?;

    transfer_from_vault(
        &accounts.token_program,
        &mut accounts.quote_vault,
        &accounts.quote_mint,
        &mut accounts.admin_quote,
        &accounts.market,
        amount,
    )
}
