use {
    crate::{
        constants::STATUS_HELD,
        errors::OptionsError,
        instructions::shared::{
            AssociatedTokenProgram, Terms, check_custody,
            create_associated_token_account_idempotent, may_reclaim, sub_owed, transfer_from_vault,
        },
        state::{Market, OptionContract},
    },
    quasar_lang::prelude::*,
    quasar_spl::prelude::*,
};

#[derive(Accounts)]
pub struct ReclaimCollateralAccountConstraints {
    #[account(mut)]
    pub writer: Signer,
    #[account(
        mut,
        seeds(underlying_mint, quote_mint, market.admin(), market.market_id(), bump = market.bump()),
        has_one(underlying_vault),
        has_one(quote_vault),
    )]
    pub market: Pda<Account<Market>>,
    #[account(
        mut,
        has_one(market),
        has_one(writer),
        close(to = writer),
        seeds(market, writer, option.id(), bump = option.bump()),
    )]
    pub option: Pda<Account<OptionContract>>,
    pub underlying_mint: InterfaceAccount<Mint>,
    pub quote_mint: InterfaceAccount<Mint>,
    #[account(mut)]
    pub underlying_vault: InterfaceAccount<TokenAccount>,
    #[account(mut)]
    pub quote_vault: InterfaceAccount<TokenAccount>,
    /// A call writer's collateral comes back here. A put writer may never
    /// have held the underlying (or may have closed the account since
    /// writing), so the handler creates it if needed, at the writer's expense.
    #[account(mut)]
    pub writer_underlying: UncheckedAccount,
    #[account(mut)]
    pub writer_quote: InterfaceAccount<TokenAccount>,
    pub token_program: Program<Token>,
    pub associated_token_program: Program<AssociatedTokenProgram>,
    pub system_program: Program<SystemProgram>,
}

/// The holder let the option expire, so the writer takes the collateral
/// back. The premium was the writer's the moment it was paid. The option
/// account closes.
#[inline(always)]
pub fn handle_reclaim_collateral(accounts: &mut ReclaimCollateralAccountConstraints) -> Result<()> {
    // The 0.1.0 build created the account while parsing the accounts, before
    // any check below; the call comes first here for the same order.
    create_associated_token_account_idempotent(
        &accounts.associated_token_program,
        &accounts.writer,
        &mut accounts.writer_underlying,
        &accounts.underlying_mint,
        &accounts.system_program,
        &accounts.token_program,
    )?;

    require!(
        accounts.option.status() == STATUS_HELD,
        OptionsError::OptionNotHeld
    );
    // The writer may reclaim once now >= expiry: the complement of the
    // holder's window, so the two can never both claim the collateral.
    let now = Clock::get()?.unix_timestamp;
    require!(
        may_reclaim(now, accounts.option.expiry()),
        OptionsError::OptionNotExpired
    );

    let terms = Terms {
        kind: accounts.option.kind(),
        underlying_amount: accounts.option.underlying_amount(),
        strike_amount: accounts.option.strike_amount(),
    };
    let collateral = terms.collateral_amount();

    let mut underlying_after = accounts.underlying_vault.amount();
    let mut quote_after = accounts.quote_vault.amount();
    if terms.is_call() {
        let owed = sub_owed(
            accounts.market.underlying_owed(),
            &mut underlying_after,
            collateral,
        )?;
        accounts.market.set_underlying_owed(owed)?;
    } else {
        let owed = sub_owed(accounts.market.quote_owed(), &mut quote_after, collateral)?;
        accounts.market.set_quote_owed(owed)?;
    }
    check_custody(&accounts.market, underlying_after, quote_after)?;

    if terms.is_call() {
        transfer_from_vault(
            &accounts.token_program,
            &mut accounts.underlying_vault,
            &accounts.underlying_mint,
            &mut accounts.writer_underlying,
            &accounts.market,
            collateral,
        )
    } else {
        transfer_from_vault(
            &accounts.token_program,
            &mut accounts.quote_vault,
            &accounts.quote_mint,
            &mut accounts.writer_quote,
            &accounts.market,
            collateral,
        )
    }
    // The option closes to the writer through `close(to = writer)`.
}
