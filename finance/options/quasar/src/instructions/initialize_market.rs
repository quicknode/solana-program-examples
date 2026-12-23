use {
    crate::{
        InitializeMarketArgs,
        constants::BASIS_POINTS_DENOMINATOR,
        errors::OptionsError,
        state::{Market, QuoteVaultPda, UnderlyingVaultPda},
    },
    quasar_lang::{prelude::*, system, sysvar::RentSource, wrapper::ProgramId},
    quasar_spl::prelude::*,
};

/// The length of a classic SPL Token account.
const TOKEN_ACCOUNT_LEN: usize = 165;

/// SPL Token's `InitializeAccount3` instruction index.
const INITIALIZE_ACCOUNT_3: u8 = 18;

// The mints and vaults are `InterfaceAccount`s, not `Account`s: Quasar
// 0.2.0's IDL build cannot describe the classic layout's `COption` fields, so
// `Account<Mint>` fails `quasar build`. `Program<Token>` still limits every
// call to classic SPL Token, which refuses Token-2022 accounts.
#[derive(Accounts)]
#[data(InitializeMarketArgs)]
pub struct InitializeMarketAccountConstraints {
    /// Pays the rent and becomes the market's admin. Any wallet can be one.
    #[account(mut)]
    pub admin: Signer,
    // One venue per pair of tokens, admin and `market_id`. Every option
    // written on this venue shares its two vaults and its one fee.
    #[account(
        init(payer = admin),
        seeds(underlying_mint, quote_mint, admin, data.market_id)
    )]
    pub market: Pda<Account<Market>>,
    pub underlying_mint: InterfaceAccount<Mint>,
    pub quote_mint: InterfaceAccount<Mint>,
    // The market account is the token authority of both vaults: it signs
    // every transfer out of them with its own PDA seeds. Quasar 0.2.0's
    // `init(..), token(..)` takes no `seeds`, so the handler creates each
    // vault at its PDA and initializes it with hand-built calls.
    #[account(mut, seeds(market))]
    pub underlying_vault: Pda<UncheckedAccount, UnderlyingVaultPda>,
    #[account(mut, seeds(market))]
    pub quote_vault: Pda<UncheckedAccount, QuoteVaultPda>,
    pub token_program: Program<Token>,
    pub system_program: Program<SystemProgram>,
    pub rent: Sysvar<Rent>,
}

#[inline(always)]
pub fn handle_initialize_market(
    accounts: &mut InitializeMarketAccountConstraints,
    market_id: u64,
    fee_bps: u16,
) -> Result<()> {
    // Anyone can create a market. The signer becomes its admin, who collects
    // the fees, and chooses the fee taken from every premium. The market's
    // address includes the admin's address and `market_id`, so nobody can
    // create a market at an address another wallet would get, and a pair of
    // tokens can have many markets. Writers and buyers choose which market
    // to trade on by its address.

    // Options on a token settled in the same token are meaningless.
    require!(
        accounts.underlying_mint.address() != accounts.quote_mint.address(),
        OptionsError::InvalidParameter
    );
    // A fee of 100% or more would leave the writer nothing from a sale. Zero
    // is allowed: a venue run at cost is a valid choice.
    require!(
        fee_bps < BASIS_POINTS_DENOMINATOR as u16,
        OptionsError::InvalidParameter
    );

    accounts.market.set_inner(&Market {
        admin: *accounts.admin.address(),
        market_id,
        underlying_mint: *accounts.underlying_mint.address(),
        quote_mint: *accounts.quote_mint.address(),
        underlying_vault: *accounts.underlying_vault.address(),
        quote_vault: *accounts.quote_vault.address(),
        underlying_owed: 0,
        quote_owed: 0,
        fees_owed: 0,
        fee_bps,
        bump: accounts.market.bump(),
    })?;

    // Create each vault at its PDA, owned by the Token program, then make it
    // a token account of its mint with the market as its authority. The
    // 0.1.0 build declared the vaults `init(idempotent)`, but nothing can
    // create an account at either address before this call: only this
    // program can sign for them, and the market `init` above refuses a
    // second run.
    let market = *accounts.market.address();
    let underlying_signer =
        UnderlyingVaultPda::seeds(&market).with_bump(accounts.underlying_vault.bump());
    system::create(
        &accounts.system_program,
        &accounts.admin,
        &mut accounts.underlying_vault,
        TOKEN_ACCOUNT_LEN,
        &Token::ID,
        Some(&underlying_signer),
        &RentSource::new(Some(accounts.rent.entry())),
    )?;
    initialize_account3(
        &accounts.token_program,
        &mut accounts.underlying_vault,
        &accounts.underlying_mint,
        &market,
    )
    .invoke()?;

    let quote_signer = QuoteVaultPda::seeds(&market).with_bump(accounts.quote_vault.bump());
    system::create(
        &accounts.system_program,
        &accounts.admin,
        &mut accounts.quote_vault,
        TOKEN_ACCOUNT_LEN,
        &Token::ID,
        Some(&quote_signer),
        &RentSource::new(Some(accounts.rent.entry())),
    )?;
    initialize_account3(
        &accounts.token_program,
        &mut accounts.quote_vault,
        &accounts.quote_mint,
        &market,
    )
    .invoke()
}

/// Initializes `account`, already created with the token account's length
/// and owned by the Token program, as a token account of `mint` owned by
/// `owner`: the tag, then the owner, as
/// `spl_token::instruction::InitializeAccount3` lays it out. `quasar_spl`
/// 0.2.0 keeps its own initializer private to the `token(..)` constraint.
fn initialize_account3<'a, W: Wrapper>(
    token_program: &'a Program<Token>,
    account: &'a mut W,
    mint: &'a InterfaceAccount<Mint>,
    owner: &Address,
) -> quasar_lang::cpi::Cpi<'a, Token, 2, 33> {
    let mut data = [0u8; 33];
    data[0] = INITIALIZE_ACCOUNT_3;
    data[1..].copy_from_slice(owner.as_ref());
    quasar_lang::cpi::Cpi::new(
        token_program,
        [
            quasar_lang::cpi::CpiAccount::writable(account),
            quasar_lang::cpi::CpiAccount::readonly(mint),
        ],
        data,
    )
}
