use {
    crate::{
        BaseVaultPda, InitializeMarketArgs, QuoteVaultPda,
        constants::BASIS_POINTS_DENOMINATOR,
        instructions::shared::{err, error},
        state::Market,
        token_calls::{TOKEN_ACCOUNT_LEN, initialize_account3},
    },
    quasar_lang::{prelude::*, system, sysvar::RentSource, wrapper::ProgramId},
    quasar_spl::prelude::*,
};

#[derive(Accounts)]
#[data(InitializeMarketArgs)]
pub struct InitializeMarket {
    /// Pays the rent and becomes the market's operator. Any wallet may call.
    #[account(mut)]
    pub operator: Signer,
    // The address includes the creator and a number the creator picks, so
    // each creator has their own addresses for a pair: Mallory creating a
    // market cannot occupy the address Alice's market will have.
    #[account(
        init(payer = operator),
        seeds(base_mint, quote_mint, operator, data.market_id)
    )]
    pub market: Pda<Account<Market>>,
    pub base_mint: InterfaceAccount<Mint>,
    pub quote_mint: InterfaceAccount<Mint>,
    /// CHECK: its key and its owning program are stored on the market; every
    /// read requires that owner and validates layout, scale, freshness, and
    /// confidence.
    pub oracle_feed: UncheckedAccount,
    // The market account itself is the token authority of both vaults and
    // signs their outgoing transfers with its own seeds, so no separate
    // signing account is needed. Quasar 0.2.0's `init(..), token(..)` takes
    // no `seeds`, so the handler creates each vault at its PDA and
    // initializes it with hand-built calls.
    #[account(mut, seeds(market))]
    pub base_vault: Pda<UncheckedAccount, BaseVaultPda>,
    #[account(mut, seeds(market))]
    pub quote_vault: Pda<UncheckedAccount, QuoteVaultPda>,
    pub token_program: Program<Token>,
    pub system_program: Program<SystemProgram>,
    pub rent: Sysvar<Rent>,
}

#[inline(always)]
pub fn handle_initialize_market(
    accounts: &mut InitializeMarket,
    market_id: u64,
    oracle_scale: u32,
    spread_bps: u16,
    max_confidence_bps: u16,
) -> Result<()> {
    let denominator = BASIS_POINTS_DENOMINATOR as u16;
    // A market quoting the same token against itself prices nothing.
    if accounts.base_mint.address() == accounts.quote_mint.address() {
        return Err(err(error::INVALID_PARAMETER));
    }
    // Zero spread quotes the oracle price for free while paying adverse
    // selection on every fill; at or above 100% the bid stops meaning anything.
    if spread_bps == 0 || spread_bps >= denominator {
        return Err(err(error::INVALID_PARAMETER));
    }
    // Zero would reject every real feed; above 100% is meaningless.
    if max_confidence_bps == 0 || max_confidence_bps >= denominator {
        return Err(err(error::INVALID_PARAMETER));
    }

    let base_decimals = accounts.base_mint.decimals();
    let quote_decimals = accounts.quote_mint.decimals();
    let bump = accounts.market.bump();
    accounts.market.set_inner(&Market {
        operator: *accounts.operator.address(),
        market_id,
        base_mint: *accounts.base_mint.address(),
        quote_mint: *accounts.quote_mint.address(),
        oracle_feed: *accounts.oracle_feed.address(),
        price_feed_program: *accounts.oracle_feed.owner(),
        base_vault: *accounts.base_vault.address(),
        quote_vault: *accounts.quote_vault.address(),
        oracle_scale,
        base_decimals,
        quote_decimals,
        spread_bps,
        max_confidence_bps,
        paused: 0,
        bump,
    })?;

    // Create each vault at its PDA, owned by the Token program, then make it
    // a token account of its mint with the market as its authority.
    let market = *accounts.market.address();
    let rent = RentSource::new(Some(accounts.rent.entry()));
    let base_vault_signer = BaseVaultPda::seeds(&market).with_bump(accounts.base_vault.bump());
    system::create(
        &accounts.system_program,
        &accounts.operator,
        &mut accounts.base_vault,
        TOKEN_ACCOUNT_LEN,
        &Token::ID,
        Some(&base_vault_signer),
        &rent,
    )?;
    initialize_account3(
        &accounts.token_program,
        &mut accounts.base_vault,
        &accounts.base_mint,
        &market,
    )
    .invoke()?;

    let quote_vault_signer = QuoteVaultPda::seeds(&market).with_bump(accounts.quote_vault.bump());
    system::create(
        &accounts.system_program,
        &accounts.operator,
        &mut accounts.quote_vault,
        TOKEN_ACCOUNT_LEN,
        &Token::ID,
        Some(&quote_vault_signer),
        &rent,
    )?;
    initialize_account3(
        &accounts.token_program,
        &mut accounts.quote_vault,
        &accounts.quote_mint,
        &market,
    )
    .invoke()?;
    Ok(())
}
