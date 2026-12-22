use quasar_lang::{pda::Seeds, prelude::*, system, sysvar::RentSource, wrapper::ProgramId};
use quasar_spl::prelude::*;

use crate::errors::OrderBookError;
use crate::state::{BaseVaultPda, FeeVaultPda, Market, QuoteVaultPda, load_order_book_init};
use crate::token_calls::{TOKEN_ACCOUNT_LEN, initialize_account3};

// Basis points are hundredths of a percent; 10000 bps == 100%. Fees above 100%
// would be nonsensical, so we cap here.
const MAX_FEE_BASIS_POINTS: u16 = 10_000;

/// The loader that owns every upgradeable program and its `ProgramData`
/// account.
const UPGRADEABLE_LOADER_ID: Address =
    Address::from_str_const("BPFLoaderUpgradeab1e11111111111111111111111");

/// Layout of a `ProgramData` account: a 4-byte tag, the 8-byte slot of the
/// last deploy, a 1-byte flag saying whether there is an upgrade authority,
/// then the authority's 32-byte address.
const PROGRAM_DATA_TAG: [u8; 4] = [3, 0, 0, 0];
const HAS_UPGRADE_AUTHORITY_OFFSET: usize = 12;
const UPGRADE_AUTHORITY_OFFSET: usize = 13;
const UPGRADE_AUTHORITY_END: usize = UPGRADE_AUTHORITY_OFFSET + 32;

#[derive(Accounts)]
pub struct InitializeMarketAccountConstraints {
    /// Pays the rent, becomes the market's authority, and must be the
    /// program's upgrade authority.
    #[account(mut)]
    pub authority: Signer,

    #[account(init(payer = authority), seeds(base_mint, quote_mint))]
    pub market: Pda<Account<Market>>,

    // The order book is a ~180 KB zero-copy account (two 1024-slot critbit
    // slabs back to back). Solana's BPF runtime caps inner-CPI account
    // allocations at 10 KB, so it can't be `init`-ed here: the client must call
    // system_program::create_account directly before this instruction, sizing
    // the account to ORDER_BOOK_ACCOUNT_SIZE, owned by this program, and
    // zero-initialized. The handler verifies ownership + the zero
    // discriminator, then stamps and initializes it in place.
    //
    // Not a PDA. create_account requires the new account to sign its own
    // creation, and a PDA has no key to sign with, so the client generates a
    // real keypair for it. The program ties this account to its market via the
    // market's stored `order_book` field, not via seeds.
    #[account(mut)]
    pub order_book: UncheckedAccount,

    // Token accounts and mints are `InterfaceAccount`s, not `Account`s:
    // Quasar 0.2.0's IDL build cannot describe the classic layout's
    // `COption` fields. `Program<Token>` still limits every call to classic
    // SPL Token, which refuses Token-2022 accounts.
    pub base_mint: InterfaceAccount<Mint>,
    pub quote_mint: InterfaceAccount<Mint>,

    // The three vaults are token accounts at PDAs of the market, with the
    // market as their authority. Quasar 0.2.0's `init(..), token(..)` takes
    // no `seeds`, so `seeds(market)` only checks each address here, and the
    // handler creates and initializes the vaults with hand-built calls.
    #[account(mut, seeds(market))]
    pub base_vault: Pda<UncheckedAccount, BaseVaultPda>,

    #[account(mut, seeds(market))]
    pub quote_vault: Pda<UncheckedAccount, QuoteVaultPda>,

    // Taker fees accumulate here (quote mint). Separate from quote_vault so
    // maker-owed balances and market-earned fees can't be confused.
    #[account(mut, seeds(market))]
    pub fee_vault: Pda<UncheckedAccount, FeeVaultPda>,

    /// This program's `ProgramData` account, which the loader keeps at the
    /// address derived from the program's address. It stores the program's
    /// upgrade authority.
    pub program_data: UncheckedAccount,

    pub rent: Sysvar<Rent>,
    pub token_program: Program<Token>,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
pub fn handle_initialize_market(
    accounts: &mut InitializeMarketAccountConstraints,
    fee_basis_points: u16,
    tick_size: u64,
    base_lot_size: u64,
    quote_lot_size: u64,
    min_order_size: u64,
) -> Result<()> {
    // A market's address comes from its two tokens, so there is one market
    // per pair, and its fee, lot sizes and authority are fixed when it is
    // created. Only the wallet that can upgrade the program may create one:
    // that wallet already controls the program's code, so this trusts nobody
    // new. Without this check the first wallet to call would choose those
    // parameters for the pair and collect its fees.
    let (program_data_pda, _) =
        Seeds::new([crate::ID.as_ref()]).canonical(&UPGRADEABLE_LOADER_ID)?;
    if accounts.program_data.address() != &program_data_pda {
        return Err(ProgramError::InvalidSeeds);
    }
    if accounts.program_data.owner() != &UPGRADEABLE_LOADER_ID {
        return Err(ProgramError::IllegalOwner);
    }
    let program_data = accounts.program_data.data();
    let authority_address = accounts.authority.address();
    if program_data.len() < UPGRADE_AUTHORITY_END
        || program_data[..PROGRAM_DATA_TAG.len()] != PROGRAM_DATA_TAG
        || program_data[HAS_UPGRADE_AUTHORITY_OFFSET] != 1
        || &program_data[UPGRADE_AUTHORITY_OFFSET..UPGRADE_AUTHORITY_END]
            != authority_address.as_ref()
    {
        return Err(OrderBookError::NotUpgradeAuthority.into());
    }

    require!(tick_size > 0, OrderBookError::InvalidTickSize);
    require!(base_lot_size > 0, OrderBookError::InvalidBaseLotSize);
    require!(quote_lot_size > 0, OrderBookError::InvalidQuoteLotSize);
    require!(min_order_size > 0, OrderBookError::BelowMinOrderSize);
    require!(
        fee_basis_points <= MAX_FEE_BASIS_POINTS,
        OrderBookError::InvalidFeeBasisPoints
    );

    let market_address = *accounts.market.address();
    let order_book_address = *accounts.order_book.address();

    // Initialize the order book in place. The client pre-created it as a
    // program-owned, zeroed account; verify ownership before casting.
    require!(
        *accounts.order_book.owner() == crate::ID,
        OrderBookError::InvalidOrderBookOwner
    );
    let order_book = load_order_book_init(accounts.order_book.data_mut())?;
    // The order book is not a PDA, so its stored `bump` is unused (0).
    order_book.initialize(market_address.to_bytes(), 0);

    // Create each vault at its PDA, owned by the Token program, then make it
    // a token account of its mint with the market as its authority.
    let rent = RentSource::new(Some(accounts.rent.entry()));
    let base_vault_signer =
        BaseVaultPda::seeds(&market_address).with_bump(accounts.base_vault.bump());
    system::create(
        &accounts.system_program,
        &accounts.authority,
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
        &market_address,
    )
    .invoke()?;

    let quote_vault_signer =
        QuoteVaultPda::seeds(&market_address).with_bump(accounts.quote_vault.bump());
    system::create(
        &accounts.system_program,
        &accounts.authority,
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
        &market_address,
    )
    .invoke()?;

    let fee_vault_signer = FeeVaultPda::seeds(&market_address).with_bump(accounts.fee_vault.bump());
    system::create(
        &accounts.system_program,
        &accounts.authority,
        &mut accounts.fee_vault,
        TOKEN_ACCOUNT_LEN,
        &Token::ID,
        Some(&fee_vault_signer),
        &rent,
    )?;
    initialize_account3(
        &accounts.token_program,
        &mut accounts.fee_vault,
        &accounts.quote_mint,
        &market_address,
    )
    .invoke()?;

    let bump = accounts.market.bump();
    accounts.market.set_inner(&Market {
        authority: *accounts.authority.address(),
        base_mint: *accounts.base_mint.address(),
        quote_mint: *accounts.quote_mint.address(),
        base_vault: *accounts.base_vault.address(),
        quote_vault: *accounts.quote_vault.address(),
        fee_vault: *accounts.fee_vault.address(),
        order_book: order_book_address,
        fee_basis_points,
        tick_size,
        base_lot_size,
        quote_lot_size,
        min_order_size,
        is_active: true,
        bump,
    })?;

    Ok(())
}
