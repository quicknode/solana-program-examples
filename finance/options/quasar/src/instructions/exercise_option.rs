use {
    crate::{
        constants::{STATUS_EXERCISED, STATUS_HELD},
        errors::OptionsError,
        instructions::shared::{
            Terms, add_owed, check_custody, may_exercise, sub_owed, transfer_checked,
            transfer_from_vault,
        },
        state::{Market, OptionContract},
    },
    quasar_lang::prelude::*,
    quasar_spl::prelude::*,
};

#[derive(Accounts)]
pub struct ExerciseOptionAccountConstraints {
    #[account(mut)]
    pub holder: Signer,
    /// CHECK: bound to the option via `has_one(writer)`; a seed of the option
    /// PDA.
    pub writer: UncheckedAccount,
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
        has_one(holder),
        seeds(market, writer, option.id(), bump = option.bump()),
    )]
    pub option: Pda<Account<OptionContract>>,
    pub underlying_mint: InterfaceAccount<Mint>,
    pub quote_mint: InterfaceAccount<Mint>,
    #[account(mut)]
    pub underlying_vault: InterfaceAccount<TokenAccount>,
    #[account(mut)]
    pub quote_vault: InterfaceAccount<TokenAccount>,
    /// Unlike the Anchor sibling, both holder accounts must already exist.
    #[account(mut)]
    pub holder_underlying: InterfaceAccount<TokenAccount>,
    #[account(mut)]
    pub holder_quote: InterfaceAccount<TokenAccount>,
    pub token_program: Program<Token>,
}

/// Exercise a held option before expiry. A call holder pays the strike and takes
/// the underlying; a put holder delivers the underlying and takes the strike.
/// The payment stays in the vault, owed to the writer, until they call
/// `collect_proceeds`. No price is read: whether exercising is worth it is
/// the holder's decision.
#[inline(always)]
pub fn handle_exercise_option(accounts: &mut ExerciseOptionAccountConstraints) -> Result<()> {
    require!(
        accounts.option.status() == STATUS_HELD,
        OptionsError::OptionNotHeld
    );
    // The holder may exercise while now < expiry.
    let now = Clock::get()?.unix_timestamp;
    require!(
        may_exercise(now, accounts.option.expiry()),
        OptionsError::OptionExpired
    );

    let terms = Terms {
        kind: accounts.option.kind(),
        underlying_amount: accounts.option.underlying_amount(),
        strike_amount: accounts.option.strike_amount(),
    };

    // Effects: the option is exercised, and the vault now owes the writer the
    // payment instead of owing the holder the collateral.
    accounts.option.set_status(STATUS_EXERCISED)?;
    let mut underlying_after = accounts.underlying_vault.amount();
    let mut quote_after = accounts.quote_vault.amount();
    if terms.is_call() {
        let underlying_owed = sub_owed(
            accounts.market.underlying_owed(),
            &mut underlying_after,
            terms.underlying_amount,
        )?;
        accounts.market.set_underlying_owed(underlying_owed)?;
        let quote_owed = add_owed(
            accounts.market.quote_owed(),
            &mut quote_after,
            terms.strike_amount,
        )?;
        accounts.market.set_quote_owed(quote_owed)?;
    } else {
        let quote_owed = sub_owed(
            accounts.market.quote_owed(),
            &mut quote_after,
            terms.strike_amount,
        )?;
        accounts.market.set_quote_owed(quote_owed)?;
        let underlying_owed = add_owed(
            accounts.market.underlying_owed(),
            &mut underlying_after,
            terms.underlying_amount,
        )?;
        accounts.market.set_underlying_owed(underlying_owed)?;
    }
    check_custody(&accounts.market, underlying_after, quote_after)?;

    // The holder pays in, then the vault pays out, atomically or not at all.
    // Neither transfer touches an account the other one moves tokens through,
    // so no account needs `reload()` between them.
    if terms.is_call() {
        transfer_checked(
            &accounts.token_program,
            &mut accounts.holder_quote,
            &accounts.quote_mint,
            &mut accounts.quote_vault,
            &accounts.holder,
            terms.strike_amount,
        )
        .invoke()?;
        transfer_from_vault(
            &accounts.token_program,
            &mut accounts.underlying_vault,
            &accounts.underlying_mint,
            &mut accounts.holder_underlying,
            &accounts.market,
            terms.underlying_amount,
        )
    } else {
        transfer_checked(
            &accounts.token_program,
            &mut accounts.holder_underlying,
            &accounts.underlying_mint,
            &mut accounts.underlying_vault,
            &accounts.holder,
            terms.underlying_amount,
        )
        .invoke()?;
        transfer_from_vault(
            &accounts.token_program,
            &mut accounts.quote_vault,
            &accounts.quote_mint,
            &mut accounts.holder_quote,
            &accounts.market,
            terms.strike_amount,
        )
    }
}
