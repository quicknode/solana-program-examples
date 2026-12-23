// v2's `#[derive(Accounts)]` binds the `#[instruction(...)]` args in more
// than one generated item, and only the one evaluating the constraints below
// reads them, so the binding looks unused to rustc even though the market's
// `seeds` use `market_id`.
#![allow(unused_variables)]

use anchor_lang::prelude::*;
use anchor_spl::token;
use anchor_spl::token_interface::{Mint, TokenAccount, TokenInterface};

use crate::errors::ErrorCode;
use crate::state::{
    Market, OrderBook, BASE_VAULT_SEED, FEE_VAULT_SEED, MARKET_SEED, QUOTE_VAULT_SEED,
};
use crate::transfer_fee::require_no_transfer_fee;

// Basis points are hundredths of a percent; 10000 bps == 100%. Fees above 100%
// would be nonsensical, so we cap here.
const MAX_FEE_BASIS_POINTS: u16 = 10_000;

pub fn handle_initialize_market(
    context: &mut Context<InitializeMarketAccountConstraints>,
    fee_basis_points: u16,
    tick_size: u64,
    base_lot_size: u64,
    quote_lot_size: u64,
    min_order_size: u64,
    market_id: u64,
) -> Result<()> {
    // The market records the amounts sent to its vaults, so a token that
    // keeps a fee from every transfer cannot be its base or quote token.
    require_no_transfer_fee(context.accounts.base_mint.account())?;
    require_no_transfer_fee(context.accounts.quote_mint.account())?;

    require!(tick_size > 0, ErrorCode::InvalidTickSize);
    require!(base_lot_size > 0, ErrorCode::InvalidBaseLotSize);
    require!(quote_lot_size > 0, ErrorCode::InvalidQuoteLotSize);
    require!(min_order_size > 0, ErrorCode::BelowMinOrderSize);
    require!(
        fee_basis_points <= MAX_FEE_BASIS_POINTS,
        ErrorCode::InvalidFeeBasisPoints
    );

    let market = &mut context.accounts.market;
    // The creator is the market's authority for good: no instruction changes
    // it, and it is one of the seeds of the market's address.
    market.authority = *context.accounts.authority.address();
    market.market_id = market_id;
    market.base_mint = *context.accounts.base_mint.address();
    market.quote_mint = *context.accounts.quote_mint.address();
    market.base_vault = *context.accounts.base_vault.address();
    market.quote_vault = *context.accounts.quote_vault.address();
    market.fee_vault = *context.accounts.fee_vault.address();
    market.order_book = *context.accounts.order_book.address();
    market.fee_basis_points = fee_basis_points;
    market.tick_size = tick_size;
    market.base_lot_size = base_lot_size;
    market.quote_lot_size = quote_lot_size;
    market.min_order_size = min_order_size;
    market.is_active = true;
    market.bump = context.bumps.market;

    // Zero-copy account: v2's `Account<T>` derefs straight to `T`, so the slab
    // is written in place with no `load_init` / `load_mut` step. The order book
    // is not a PDA (see the comment on the `order_book` account below), so
    // `bump` is unused and stored as 0.
    let market_address = *context.accounts.market.address();
    context.accounts.order_book.initialize(market_address, 0);

    Ok(())
}

#[derive(Accounts)]
#[instruction(
    _fee_basis_points: u16,
    _tick_size: u64,
    _base_lot_size: u64,
    _quote_lot_size: u64,
    _min_order_size: u64,
    market_id: u64
)]
pub struct InitializeMarketAccountConstraints {
    // Anyone can create a market. Its address comes from the two tokens, the
    // creator's address and a number the creator picks, so every creator has
    // their own addresses for a pair and nobody can take the address another
    // creator expects. A creator who wants a second market for the same pair
    // picks a different `market_id`.
    #[account(
        init,
        payer = authority,
        space = Market::DISCRIMINATOR.len() + Market::INIT_SPACE,
        seeds = [
            MARKET_SEED,
            base_mint.address().as_ref(),
            quote_mint.address().as_ref(),
            authority.address().as_ref(),
            market_id.to_le_bytes(),
        ],
        bump
    )]
    pub market: BorshAccount<Market>,

    // The order book is a zero-copy account (~180 KB: two 1024-slot critbit
    // slabs back to back). Solana's BPF runtime caps inner-CPI account
    // allocations at 10 KB, so we can't use Anchor's `init` here - the
    // client must call system_program::create_account directly before this
    // instruction, sizing the account to ORDER_BOOK_ACCOUNT_SIZE, owned by
    // this program, and zero-initialized.
    //
    // `#[account(zeroed)]` verifies the account is owned by this program
    // and has its discriminator unset, which is exactly what a freshly
    // create_account-d account looks like. The handler then stamps the
    // discriminator + struct via `load_init()`.
    //
    // This is not a PDA. create_account requires the new account to sign
    // its own creation, and a PDA has no private key to sign with, so the
    // client must generate a real keypair for it. The program ties this
    // account to its market via `address = market.order_book`, not via
    // seeds.
    #[account(zeroed)]
    pub order_book: Account<OrderBook>,

    pub base_mint: InterfaceAccount<Mint>,

    pub quote_mint: InterfaceAccount<Mint>,

    #[account(
        init,
        payer = authority,
        seeds = [BASE_VAULT_SEED, market.address().as_ref()],
        bump,
        token::mint = base_mint,
        token::authority = market,
        token::token_program = token_program
    )]
    pub base_vault: InterfaceAccount<TokenAccount>,

    #[account(
        init,
        payer = authority,
        seeds = [QUOTE_VAULT_SEED, market.address().as_ref()],
        bump,
        token::mint = quote_mint,
        token::authority = market,
        token::token_program = token_program
    )]
    pub quote_vault: InterfaceAccount<TokenAccount>,

    // Taker fees accumulate here (quote mint). Separate from quote_vault so
    // maker-owed balances and market-earned fees can't be confused.
    #[account(
        init,
        payer = authority,
        seeds = [FEE_VAULT_SEED, market.address().as_ref()],
        bump,
        token::mint = quote_mint,
        token::authority = market,
        token::token_program = token_program
    )]
    pub fee_vault: InterfaceAccount<TokenAccount>,

    /// The market's creator: pays the rent and becomes the market's
    /// authority. Any wallet can sign here.
    #[account(mut)]
    pub authority: Signer,

    pub token_program: Interface<TokenInterface>,

    pub system_program: Program<System>,
}
