use quasar_lang::prelude::*;
use quasar_spl::prelude::*;

use crate::errors::OrderBookError;
use crate::state::{
    load_order_book_init, BaseVaultPda, FeeVaultPda, Market, MarketInner, QuoteVaultPda,
};

// Basis points are hundredths of a percent; 10000 bps == 100%. Fees above 100%
// would be nonsensical, so we cap here.
const MAX_FEE_BASIS_POINTS: u16 = 10_000;

/// The loader that owns every upgradeable program and its `ProgramData`
/// account.
const UPGRADEABLE_LOADER_ID: Address = address!("BPFLoaderUpgradeab1e11111111111111111111111");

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

    #[account(
        init,
        payer = authority,
        address = Market::seeds(base_mint.address(), quote_mint.address())
    )]
    pub market: Account<Market>,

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

    pub base_mint: Account<Mint>,
    pub quote_mint: Account<Mint>,

    #[account(
        init,
        payer = authority,
        address = BaseVaultPda::seeds(market.address()),
        token(mint = base_mint, authority = market, token_program = token_program),
    )]
    pub base_vault: Account<Token>,

    #[account(
        init,
        payer = authority,
        address = QuoteVaultPda::seeds(market.address()),
        token(mint = quote_mint, authority = market, token_program = token_program),
    )]
    pub quote_vault: Account<Token>,

    // Taker fees accumulate here (quote mint). Separate from quote_vault so
    // maker-owed balances and market-earned fees can't be confused.
    #[account(
        init,
        payer = authority,
        address = FeeVaultPda::seeds(market.address()),
        token(mint = quote_mint, authority = market, token_program = token_program),
    )]
    pub fee_vault: Account<Token>,

    /// This program's `ProgramData` account, which the loader keeps at the
    /// address derived from the program's address. It stores the program's
    /// upgrade authority.
    pub program_data: UncheckedAccount,

    pub rent: Sysvar<Rent>,
    pub token_program: Program<TokenProgram>,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
#[allow(clippy::too_many_arguments)]
pub fn handle_initialize_market(
    accounts: &mut InitializeMarketAccountConstraints,
    fee_basis_points: u16,
    tick_size: u64,
    base_lot_size: u64,
    quote_lot_size: u64,
    min_order_size: u64,
    bumps: &InitializeMarketAccountConstraintsBumps,
) -> Result<(), ProgramError> {
    // A market's address comes from its two tokens, so there is one market
    // per pair, and its fee, lot sizes and authority are fixed when it is
    // created. Only the wallet that can upgrade the program may create one:
    // that wallet already controls the program's code, so this trusts nobody
    // new. Without this check the first wallet to call would choose those
    // parameters for the pair and collect its fees.
    let (program_data_pda, _) =
        quasar_lang::pda::try_find_program_address(&[crate::ID.as_ref()], &UPGRADEABLE_LOADER_ID)?;
    let program_data_view = accounts.program_data.to_account_view();
    if program_data_view.address() != &program_data_pda {
        return Err(ProgramError::InvalidSeeds);
    }
    if !program_data_view.owned_by(&UPGRADEABLE_LOADER_ID) {
        return Err(ProgramError::IllegalOwner);
    }
    let program_data = program_data_view.try_borrow()?;
    let authority_address = accounts.authority.to_account_view().address();
    if program_data.len() < UPGRADE_AUTHORITY_END
        || program_data[..PROGRAM_DATA_TAG.len()] != PROGRAM_DATA_TAG
        || program_data[HAS_UPGRADE_AUTHORITY_OFFSET] != 1
        || &program_data[UPGRADE_AUTHORITY_OFFSET..UPGRADE_AUTHORITY_END]
            != authority_address.as_ref()
    {
        return Err(OrderBookError::NotUpgradeAuthority.into());
    }
    drop(program_data);

    require!(tick_size > 0, OrderBookError::InvalidTickSize);
    require!(base_lot_size > 0, OrderBookError::InvalidBaseLotSize);
    require!(quote_lot_size > 0, OrderBookError::InvalidQuoteLotSize);
    require!(min_order_size > 0, OrderBookError::BelowMinOrderSize);
    require!(
        fee_basis_points <= MAX_FEE_BASIS_POINTS,
        OrderBookError::InvalidFeeBasisPoints
    );

    let market_address = *accounts.market.address();
    let order_book_address = *accounts.order_book.to_account_view().address();

    // Initialize the order book in place. The client pre-created it as a
    // program-owned, zeroed account; verify ownership before casting.
    {
        let view = accounts.order_book.to_account_view();
        require!(
            view.owned_by(&crate::ID),
            OrderBookError::InvalidOrderBookOwner
        );
        // SAFETY: `order_book` is writable and not aliased elsewhere in this
        // instruction. The cast mirrors the read-only raw-slice pattern used
        // in the pyth example, extended to a mutable slice for initialization.
        let data =
            unsafe { core::slice::from_raw_parts_mut(view.data_ptr() as *mut u8, view.data_len()) };
        let order_book = load_order_book_init(data)?;
        // The order book is not a PDA, so its stored `bump` is unused (0).
        order_book.initialize(market_address.to_bytes(), 0);
    }

    accounts.market.set_inner(MarketInner {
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
        is_active: PodBool::from(true),
        bump: bumps.market,
    });

    Ok(())
}
