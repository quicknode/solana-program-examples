use {
    crate::{
        WriteOptionArgs,
        constants::STATUS_LISTED,
        errors::OptionsError,
        instructions::shared::{
            AssociatedTokenProgram, Terms, add_owed, check_custody,
            create_associated_token_account_idempotent, require_valid_kind, transfer_checked,
        },
        state::{Market, OptionContract},
    },
    quasar_lang::prelude::*,
    quasar_spl::prelude::*,
};

/// The instruction's arguments, bundled so the handler signature stays
/// readable.
#[derive(Clone, Copy)]
pub struct WriteOptionArguments {
    pub id: u64,
    pub kind: u8,
    pub underlying_amount: u64,
    pub strike_amount: u64,
    pub premium: u64,
    pub expiry: i64,
}

#[derive(Accounts)]
#[data(WriteOptionArgs)]
pub struct WriteOptionAccountConstraints {
    #[account(mut)]
    pub writer: Signer,
    #[account(
        mut,
        seeds(underlying_mint, quote_mint, market.admin(), market.market_id(), bump = market.bump()),
        has_one(underlying_vault),
        has_one(quote_vault),
    )]
    pub market: Pda<Account<Market>>,
    #[account(init(payer = writer), seeds(market, writer, data.id))]
    pub option: Pda<Account<OptionContract>>,
    pub underlying_mint: InterfaceAccount<Mint>,
    pub quote_mint: InterfaceAccount<Mint>,
    #[account(mut)]
    pub underlying_vault: InterfaceAccount<TokenAccount>,
    #[account(mut)]
    pub quote_vault: InterfaceAccount<TokenAccount>,
    /// The writer's associated token account for the underlying. A call
    /// writer pays collateral from it. A put writer may never have held the
    /// underlying, so the handler creates it if needed, at the writer's
    /// expense; it is where `collect_proceeds` pays a put writer, and
    /// `cancel_option` and `reclaim_collateral` take it too.
    #[account(mut)]
    pub writer_underlying: UncheckedAccount,
    /// A put writer pays collateral from this account, and every writer is
    /// paid their premium into it by `buy_option`. Must already exist.
    #[account(mut)]
    pub writer_quote: InterfaceAccount<TokenAccount>,
    pub token_program: Program<Token>,
    pub associated_token_program: Program<AssociatedTokenProgram>,
    pub system_program: Program<SystemProgram>,
    pub rent: Sysvar<Rent>,
}

/// Write an option. The writer posts the entire collateral up front:
/// the underlying for a call, the strike in the quote token for a put. From
/// this moment the vault holds everything a future holder could claim, which
/// is why nothing in this program ever has to be liquidated.
#[inline(always)]
pub fn handle_write_option(
    accounts: &mut WriteOptionAccountConstraints,
    arguments: WriteOptionArguments,
) -> Result<()> {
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

    require_valid_kind(arguments.kind)?;
    // A zero underlying amount is an option that delivers nothing, and a zero
    // strike amount is one that costs nothing to exercise. A zero premium is a
    // gift rather than a sale, and is refused as a mistake.
    require!(
        arguments.underlying_amount > 0 && arguments.strike_amount > 0 && arguments.premium > 0,
        OptionsError::InvalidParameter
    );
    // Written in words: the holder may exercise while now < expiry. An expiry
    // at or before now would create an option nobody could ever exercise.
    let now = Clock::get()?.unix_timestamp;
    require!(arguments.expiry > now, OptionsError::ExpiryInPast);

    let terms = Terms {
        kind: arguments.kind,
        underlying_amount: arguments.underlying_amount,
        strike_amount: arguments.strike_amount,
    };
    let collateral = terms.collateral_amount();

    // Effects before the transfer: record the option and what the vault now owes.
    accounts.option.set_inner(&OptionContract {
        id: arguments.id,
        market: *accounts.market.address(),
        writer: *accounts.writer.address(),
        holder: Address::default(),
        underlying_amount: arguments.underlying_amount,
        strike_amount: arguments.strike_amount,
        premium: arguments.premium,
        expiry: arguments.expiry,
        kind: arguments.kind,
        status: STATUS_LISTED,
        bump: accounts.option.bump(),
    })?;

    let mut underlying_after = accounts.underlying_vault.amount();
    let mut quote_after = accounts.quote_vault.amount();
    if terms.is_call() {
        let owed = add_owed(
            accounts.market.underlying_owed(),
            &mut underlying_after,
            collateral,
        )?;
        accounts.market.set_underlying_owed(owed)?;
    } else {
        let owed = add_owed(accounts.market.quote_owed(), &mut quote_after, collateral)?;
        accounts.market.set_quote_owed(owed)?;
    }
    check_custody(&accounts.market, underlying_after, quote_after)?;

    if terms.is_call() {
        transfer_checked(
            &accounts.token_program,
            &mut accounts.writer_underlying,
            &accounts.underlying_mint,
            &mut accounts.underlying_vault,
            &accounts.writer,
            collateral,
        )
        .invoke()
    } else {
        transfer_checked(
            &accounts.token_program,
            &mut accounts.writer_quote,
            &accounts.quote_mint,
            &mut accounts.quote_vault,
            &accounts.writer,
            collateral,
        )
        .invoke()
    }
}
