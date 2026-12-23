use {
    crate::{
        constants::{STATUS_HELD, STATUS_LISTED},
        errors::OptionsError,
        instructions::shared::{
            add_owed, check_custody, may_exercise, split_premium, transfer_checked,
        },
        state::{Market, OptionContract},
    },
    quasar_lang::prelude::*,
    quasar_spl::prelude::*,
};

/// The terms the buyer read from the option before signing, bundled so the
/// handler signature stays readable.
#[derive(Clone, Copy)]
pub struct BuyOptionArguments {
    pub kind: u8,
    pub underlying_amount: u64,
    pub strike_amount: u64,
    pub premium: u64,
    pub expiry: i64,
}

#[derive(Accounts)]
pub struct BuyOptionAccountConstraints {
    #[account(mut)]
    pub buyer: Signer,
    /// CHECK: bound to the option via `has_one(writer)`; a seed of the option
    /// PDA and the owner of the account the premium is paid into.
    pub writer: UncheckedAccount,
    #[account(
        mut,
        seeds(underlying_mint, quote_mint, market.admin(), market.market_id(), bump = market.bump()),
        has_one(quote_vault),
    )]
    pub market: Pda<Account<Market>>,
    #[account(
        mut,
        has_one(market),
        has_one(writer),
        seeds(market, writer, option.id(), bump = option.bump()),
    )]
    pub option: Pda<Account<OptionContract>>,
    /// CHECK: seed input for the market PDA.
    pub underlying_mint: UncheckedAccount,
    pub quote_mint: InterfaceAccount<Mint>,
    #[account(mut)]
    pub quote_vault: InterfaceAccount<TokenAccount>,
    #[account(mut)]
    pub buyer_quote: InterfaceAccount<TokenAccount>,
    /// Must be the writer's quote-token account: bound below in the handler
    /// against the token account's owner, so a buyer cannot route the
    /// premium to themselves.
    #[account(mut)]
    pub writer_quote: InterfaceAccount<TokenAccount>,
    pub token_program: Program<Token>,
}

/// Buy a listed option. The premium is the only money that changes hands: the
/// venue's fee comes out of it into the quote vault, and the rest goes
/// straight to the writer. The collateral does not move.
///
/// `arguments` are the terms the buyer read from the option before signing. A
/// writer can cancel an option and write a new one at the same address (the
/// same `id`) with a higher premium, a smaller `underlying_amount`, or a
/// sooner expiry while the buyer's transaction is on its way, so the purchase
/// is refused with `OptionTermsChanged` unless every term still matches.
#[inline(always)]
pub fn handle_buy_option(
    accounts: &mut BuyOptionAccountConstraints,
    arguments: BuyOptionArguments,
) -> Result<()> {
    require!(
        accounts.option.status() == STATUS_LISTED,
        OptionsError::OptionNotListed
    );
    // The switched-option check, before anything moves: the buyer pays only
    // for the option they saw.
    require!(
        accounts.option.kind() == arguments.kind
            && accounts.option.underlying_amount() == arguments.underlying_amount
            && accounts.option.strike_amount() == arguments.strike_amount
            && accounts.option.premium() == arguments.premium
            && accounts.option.expiry() == arguments.expiry,
        OptionsError::OptionTermsChanged
    );
    // An option nobody can exercise any more is not for sale.
    let now = Clock::get()?.unix_timestamp;
    require!(
        may_exercise(now, accounts.option.expiry()),
        OptionsError::OptionExpired
    );
    // The premium goes to the writer's own quote account, nowhere else.
    // `owner()` on the wrapper is the program that owns the account (the
    // Token program); dereferencing first reads the token account's owner
    // field.
    require!(
        (*accounts.writer_quote).owner() == accounts.writer.address()
            && accounts.writer_quote.mint() == accounts.quote_mint.address(),
        OptionsError::InvalidParameter
    );
    // A writer cannot buy their own option: the same address would sit in the
    // `buyer` and `writer` slots at once, and Quasar's account parsing
    // refuses the duplicate with `DuplicateAccount` before this handler runs,
    // whichever of the writer's token accounts the premium would come from.

    let (fee, to_writer) = split_premium(accounts.option.premium(), accounts.market.fee_bps())?;

    // Effects before the transfers.
    accounts.option.set_holder(*accounts.buyer.address())?;
    accounts.option.set_status(STATUS_HELD)?;
    let mut quote_after = accounts.quote_vault.amount();
    let fees_owed = add_owed(accounts.market.fees_owed(), &mut quote_after, fee)?;
    accounts.market.set_fees_owed(fees_owed)?;
    let underlying_after = accounts.market.underlying_owed();
    check_custody(&accounts.market, underlying_after, quote_after)?;

    transfer_checked(
        &accounts.token_program,
        &mut accounts.buyer_quote,
        &accounts.quote_mint,
        &mut accounts.writer_quote,
        &accounts.buyer,
        to_writer,
    )
    .invoke()?;
    if fee > 0 {
        // The first transfer was built by hand, so the buyer's account is
        // checked again before it is passed to the second.
        accounts.buyer_quote.reload()?;
        transfer_checked(
            &accounts.token_program,
            &mut accounts.buyer_quote,
            &accounts.quote_mint,
            &mut accounts.quote_vault,
            &accounts.buyer,
            fee,
        )
        .invoke()?;
    }
    Ok(())
}
