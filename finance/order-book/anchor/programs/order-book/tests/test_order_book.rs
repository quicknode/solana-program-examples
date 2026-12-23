//! LiteSVM tests for the order-book program.
//!
//! Covers the full lifecycle that the program supports: initialise a market,
//! create user accounts, place bids/asks (locking the appropriate vault),
//! reject invalid prices / tick-aligned prices / undersized quantities,
//! cancel orders (which credits unsettled balances), settle funds out of
//! the vaults, and - in the matching block near the bottom - cross incoming
//! orders against resting orders using price-time priority, charge the
//! configured taker fee to a fee vault, and drain the fee vault via
//! `withdraw_fees`. The pause block checks that `pause_market` stops new
//! orders and nothing else, and that `resume_market` reopens the market. The
//! closing block at the end checks that `close_order` and
//! `close_market_user` give a finished order's and an idle user's rent back
//! to the owner, and refuse while anything still rests or is owed.

use {
    anchor_lang::{
        solana_program::{
            instruction::{AccountMeta, Instruction},
            system_instruction,
        },
        // `system_program` moved to the crate root in v2, and `Pubkey` is
        // compat-only: `Address` is the same 32-byte type.
        system_program,
        Address,
        Discriminator,
        InstructionData,
        ToAccountMetas,
    },
    anchor_v2_testing::{litesvm::LiteSVM, Keypair, Signer},
    solana_compute_budget::compute_budget_limits::MAX_COMPUTE_UNIT_LIMIT,
    solana_kite::{
        build_transaction_from_instructions, create_associated_token_account, create_token_mint,
        create_wallet, get_sol_balance, get_token_account_balance, get_transaction_config,
        mint_tokens_to_token_account, send_transaction_from_instructions,
    },
};

// Keep test-side seeds in sync with `programs/order_book/src/state/*`. Duplicated
// rather than imported so tests stay self-contained and exercise the same
// byte strings a client SDK would use.
const MARKET_SEED: &[u8] = b"market";
const ORDER_SEED: &[u8] = b"order";
const MARKET_USER_SEED: &[u8] = b"market_user";
const BASE_VAULT_SEED: &[u8] = b"base_vault";
const QUOTE_VAULT_SEED: &[u8] = b"quote_vault";
const FEE_VAULT_SEED: &[u8] = b"fee_vault";

// Size of the zero-copy OrderBook account, including Anchor's 8-byte
// discriminator. Mirrors `order_book::state::ORDER_BOOK_ACCOUNT_SIZE` - duplicated
// here so tests are self-contained and stay closer to what an SDK does.
// Two 1024-leaf critbit slabs at 88 bytes per node, plus header. If you
// change this, bump the constant in `state/order_book.rs` too - the
// `#[account(zero)]` check fails if the account size is wrong.
const ORDER_BOOK_ACCOUNT_SIZE: u64 = order_book::state::ORDER_BOOK_ACCOUNT_SIZE as u64;

// NVDAx has 8 decimals onchain; USDC has 6.
const BASE_DECIMALS: u8 = 8; // NVDAx (https://explorer.solana.com/address/Xsc9qvGR1efVDFGLrVsmkzv3qi45LTBjeUKSPmx9qEh)
const QUOTE_DECIMALS: u8 = 6; // USDC

// Two-lot model for NVDAx/USDC (d_base=8, d_quote=6):
//   base_lot_size  = 10^max(8-6, 0) = 100   → 1 lot = 100 raw NVDAx
//   quote_lot_size = 10^max(6-8, 0) = 1     → 1 quote-lot = 1 raw USDC
//   raw_base  = quantity × 100
//   raw_quote = price    × quantity × 1    (= human USDC/share × lots)
//   tick_size = 1  →  $1.00 minimum price increment
const FEE_BASIS_POINTS: u16 = 10;

// The number the scenario's creator picks for its market. It is one of the
// seeds of the market's address, next to the two tokens and the creator.
const MARKET_ID: u64 = 1;

// Mirror of the program's fee rounding: ceiling division so the fee rounds
// in the program's favour (flooring would leak dust to the maker per fill).
const fn fee_ceil(gross: u64) -> u64 {
    ((gross as u128 * FEE_BASIS_POINTS as u128 + 9_999) / 10_000) as u64
}
const TICK_SIZE: u64 = 1;
const BASE_LOT_SIZE: u64 = 100;
const QUOTE_LOT_SIZE: u64 = 1;
const MIN_ORDER_SIZE: u64 = 1;

// Funding for each trader's token accounts. Large enough to cover every
// order placed in the tests with room to spare.
const TRADER_STARTING_BALANCE: u64 = 1_000_000_000;

// Shared order sizing for the tests that place a single order and then
// cancel or settle it - chosen so price * quantity stays well inside u64. No
// test places both, so the bid and the ask never cross; the matching tests
// further down choose their own prices.
const BID_PRICE: u64 = 100;
const BID_QUANTITY: u64 = 10;
const ASK_PRICE: u64 = 100;
const ASK_QUANTITY: u64 = 5;

fn token_program_id() -> Address {
    // The program accepts either the Classic Token Program or the Token
    // Extensions Program via `TokenInterface`; we use the Classic Token
    // Program for tests because solana-kite's helpers create classic mints.
    "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA"
        .parse()
        .unwrap()
}

/// A market's address comes from its two tokens, its creator's address and
/// the number the creator picked.
fn market_pda(
    program_id: &Address,
    base_mint: &Address,
    quote_mint: &Address,
    creator: &Address,
    market_id: u64,
) -> Address {
    let (market, _) = Address::find_program_address(
        &[
            MARKET_SEED,
            base_mint.as_ref(),
            quote_mint.as_ref(),
            creator.as_ref(),
            &market_id.to_le_bytes(),
        ],
        program_id,
    );
    market
}

/// The market's vaults are PDAs of the market, one seed each.
fn vault_pda(program_id: &Address, seed: &[u8], market: &Address) -> Address {
    let (vault, _) = Address::find_program_address(&[seed, market.as_ref()], program_id);
    vault
}

fn market_user_pda(program_id: &Address, market: &Address, owner: &Address) -> Address {
    let (market_user, _) = Address::find_program_address(
        &[MARKET_USER_SEED, market.as_ref(), owner.as_ref()],
        program_id,
    );
    market_user
}

fn order_pda(program_id: &Address, market: &Address, order_id: u64) -> Address {
    let (order, _) = Address::find_program_address(
        &[ORDER_SEED, market.as_ref(), &order_id.to_le_bytes()],
        program_id,
    );
    order
}

// ---------------------------------------------------------------------------
// Scenario: a market with a buyer and a seller, both funded in both mints.
// ---------------------------------------------------------------------------

struct Scenario {
    svm: LiteSVM,
    program_id: Address,
    // `payer` funds the mint authority + ATA creations during setup but is
    // not used directly by the tests afterwards.
    #[allow(dead_code)]
    payer: Keypair,
    authority: Keypair,
    buyer: Keypair,
    seller: Keypair,
    base_mint: Address,
    quote_mint: Address,
    base_vault: Address,
    quote_vault: Address,
    // Fees accumulate here (quote mint). The market PDA signs transfers out of
    // it, same as the other two vaults.
    fee_vault: Address,
    market: Address,
    // The order book is a ~180 KB zero-copy account owned by the program.
    // It's NOT a PDA - the BPF runtime caps inner-CPI allocations at 10 KB,
    // so the client must allocate it directly via system_program::CreateAccount
    // and pass it in as a signer. See `build_initialize_market_tx` for the
    // full setup.
    order_book: Keypair,
    buyer_base_ata: Address,
    buyer_quote_ata: Address,
    seller_base_ata: Address,
    seller_quote_ata: Address,
    buyer_market_user: Address,
    seller_market_user: Address,
}

fn full_setup() -> Scenario {
    let program_id = order_book::id();
    let mut svm = anchor_v2_testing::svm();
    let program_bytes = include_bytes!("../../../target/deploy/order_book.so");
    svm.add_program(program_id, program_bytes).unwrap();

    // 100 SOL for the payer is overkill, but rent + a few init-ATA hops add
    // up and a generous balance keeps setup logic simple.
    let payer = create_wallet(&mut svm, 100_000_000_000).unwrap();
    // `authority` creates the scenario's market and so becomes its authority.
    let authority = create_wallet(&mut svm, 10_000_000_000).unwrap();
    let buyer = create_wallet(&mut svm, 10_000_000_000).unwrap();
    let seller = create_wallet(&mut svm, 10_000_000_000).unwrap();

    let base_mint = create_token_mint(&mut svm, &authority, BASE_DECIMALS, None, None).unwrap();
    let quote_mint = create_token_mint(&mut svm, &authority, QUOTE_DECIMALS, None, None).unwrap();

    // Create and fund every trader's ATAs up-front so individual tests do
    // not need to worry about mint/ATA side effects, only about order-book state.
    let buyer_base_ata =
        create_associated_token_account(&mut svm, &buyer.pubkey(), &base_mint, &payer, None)
            .unwrap();
    let buyer_quote_ata =
        create_associated_token_account(&mut svm, &buyer.pubkey(), &quote_mint, &payer, None)
            .unwrap();
    let seller_base_ata =
        create_associated_token_account(&mut svm, &seller.pubkey(), &base_mint, &payer, None)
            .unwrap();
    let seller_quote_ata =
        create_associated_token_account(&mut svm, &seller.pubkey(), &quote_mint, &payer, None)
            .unwrap();

    mint_tokens_to_token_account(
        &mut svm,
        &base_mint,
        &seller_base_ata,
        TRADER_STARTING_BALANCE,
        &authority,
        None,
    )
    .unwrap();
    mint_tokens_to_token_account(
        &mut svm,
        &quote_mint,
        &buyer_quote_ata,
        TRADER_STARTING_BALANCE,
        &authority,
        None,
    )
    .unwrap();

    let market = market_pda(
        &program_id,
        &base_mint,
        &quote_mint,
        &authority.pubkey(),
        MARKET_ID,
    );
    let buyer_market_user = market_user_pda(&program_id, &market, &buyer.pubkey());
    let seller_market_user = market_user_pda(&program_id, &market, &seller.pubkey());

    // Vaults are PDAs of the market, created by initialize_market. A client
    // derives their addresses; it never chooses them.
    let base_vault = vault_pda(&program_id, BASE_VAULT_SEED, &market);
    let quote_vault = vault_pda(&program_id, QUOTE_VAULT_SEED, &market);
    let fee_vault = vault_pda(&program_id, FEE_VAULT_SEED, &market);
    let order_book = Keypair::new();

    Scenario {
        svm,
        program_id,
        payer,
        authority,
        buyer,
        seller,
        base_mint,
        quote_mint,
        base_vault,
        quote_vault,
        fee_vault,
        market,
        order_book,
        buyer_base_ata,
        buyer_quote_ata,
        seller_base_ata,
        seller_quote_ata,
        buyer_market_user,
        seller_market_user,
    }
}

// ---------------------------------------------------------------------------
// Instruction builders - one per program entry point.
// ---------------------------------------------------------------------------

/// Build the `system_program::CreateAccount` instruction the client must run
/// to allocate the ~180 KB OrderBook account before calling
/// `initialize_market`. The new account is owned by the order-book program and
/// zero-initialized; the program then runs `load_init` against it in the
/// next instruction.
///
/// Rent is whatever LiteSVM's bank quotes for that size at the current
/// rent rate; we use `minimum_balance` so the account is rent-exempt.
fn build_create_order_book_account_ix(sc: &Scenario, payer: &Address) -> Instruction {
    // LiteSVM uses the default rent schedule; minimum_balance() on the
    // 180 KB account is around 1.25 SOL - well within the 100 SOL we fund
    // the test payer with in `full_setup`.
    let rent_lamports = sc
        .svm
        .minimum_balance_for_rent_exemption(ORDER_BOOK_ACCOUNT_SIZE as usize);
    system_instruction::create_account(
        payer,
        &sc.order_book.pubkey(),
        rent_lamports,
        ORDER_BOOK_ACCOUNT_SIZE,
        &sc.program_id,
    )
}

/// `initialize_market` for the scenario's market: `sc.authority` creates it
/// under `MARKET_ID`, with `sc.order_book` as its order book.
fn build_initialize_market_ix(
    sc: &Scenario,
    fee_basis_points: u16,
    tick_size: u64,
    base_lot_size: u64,
    quote_lot_size: u64,
    min_order_size: u64,
) -> Instruction {
    build_initialize_market_ix_as(
        sc,
        &sc.authority.pubkey(),
        MARKET_ID,
        &sc.order_book.pubkey(),
        fee_basis_points,
        tick_size,
        base_lot_size,
        quote_lot_size,
        min_order_size,
    )
}

/// `initialize_market` for the scenario's token pair with any creator and
/// market id. The market and its vaults are derived here, as a client would
/// derive them.
#[allow(clippy::too_many_arguments)]
fn build_initialize_market_ix_as(
    sc: &Scenario,
    creator: &Address,
    market_id: u64,
    order_book: &Address,
    fee_basis_points: u16,
    tick_size: u64,
    base_lot_size: u64,
    quote_lot_size: u64,
    min_order_size: u64,
) -> Instruction {
    let market = market_pda(
        &sc.program_id,
        &sc.base_mint,
        &sc.quote_mint,
        creator,
        market_id,
    );
    Instruction::new_with_bytes(
        sc.program_id,
        &order_book::instruction::InitializeMarket {
            fee_basis_points,
            tick_size,
            base_lot_size,
            quote_lot_size,
            min_order_size,
            market_id,
        }
        .data(),
        order_book::accounts::InitializeMarketAccountConstraints {
            market,
            order_book: *order_book,
            base_mint: sc.base_mint,
            quote_mint: sc.quote_mint,
            base_vault: vault_pda(&sc.program_id, BASE_VAULT_SEED, &market),
            quote_vault: vault_pda(&sc.program_id, QUOTE_VAULT_SEED, &market),
            fee_vault: vault_pda(&sc.program_id, FEE_VAULT_SEED, &market),
            authority: *creator,
            token_program: token_program_id(),
            system_program: system_program::ID,
        }
        .to_account_metas(None),
    )
}

fn build_initialize_market_user_ix(sc: &Scenario, owner: &Address) -> Instruction {
    let market_user = market_user_pda(&sc.program_id, &sc.market, owner);
    Instruction::new_with_bytes(
        sc.program_id,
        &order_book::instruction::InitializeMarketUser {}.data(),
        order_book::accounts::InitializeMarketUserAccountConstraints {
            market_user,
            market: sc.market,
            owner: *owner,
            system_program: system_program::ID,
        }
        .to_account_metas(None),
    )
}

#[allow(clippy::too_many_arguments)]
fn build_place_order_ix(
    sc: &Scenario,
    owner: &Keypair,
    market_user: Address,
    user_base_account: Address,
    user_quote_account: Address,
    side: order_book::state::OrderSide,
    order_id: u64,
    price: u64,
    quantity: u64,
) -> Instruction {
    let order = order_pda(&sc.program_id, &sc.market, order_id);
    Instruction::new_with_bytes(
        sc.program_id,
        &order_book::instruction::PlaceOrder {
            side,
            price,
            quantity,
        }
        .data(),
        order_book::accounts::PlaceOrderAccountConstraints {
            market: sc.market,
            order_book: sc.order_book.pubkey(),
            order,
            market_user,
            base_vault: sc.base_vault,
            quote_vault: sc.quote_vault,
            fee_vault: sc.fee_vault,
            user_base_account,
            user_quote_account,
            base_mint: sc.base_mint,
            quote_mint: sc.quote_mint,
            owner: owner.pubkey(),
            token_program: token_program_id(),
            system_program: system_program::ID,
        }
        .to_account_metas(None),
    )
}

/// Build a `place_order` instruction with maker (order, market_user) PDA
/// pairs appended as remaining accounts. The order-book program expects them in the same
/// order the resting book will be walked - best-priced first (lowest ask
/// for a taker bid, highest bid for a taker ask), and within a price level
/// earliest-first. Every maker pair must be writable: the program mutates
/// the maker's Order (filled_quantity, status) and their MarketUser
/// (unsettled_* and open_orders).
#[allow(clippy::too_many_arguments)]
fn build_place_order_with_makers_ix(
    sc: &Scenario,
    owner: &Keypair,
    market_user: Address,
    user_base_account: Address,
    user_quote_account: Address,
    side: order_book::state::OrderSide,
    order_id: u64,
    price: u64,
    quantity: u64,
    maker_pairs: &[(u64, Address)],
) -> Instruction {
    let mut ix = build_place_order_ix(
        sc,
        owner,
        market_user,
        user_base_account,
        user_quote_account,
        side,
        order_id,
        price,
        quantity,
    );

    for (maker_order_id, maker_market_user) in maker_pairs {
        let maker_order = order_pda(&sc.program_id, &sc.market, *maker_order_id);
        ix.accounts.push(AccountMeta::new(maker_order, false));
        ix.accounts
            .push(AccountMeta::new(*maker_market_user, false));
    }

    ix
}

fn build_withdraw_fees_ix(
    sc: &Scenario,
    authority: &Address,
    authority_quote_account: Address,
) -> Instruction {
    Instruction::new_with_bytes(
        sc.program_id,
        &order_book::instruction::WithdrawFees {}.data(),
        order_book::accounts::WithdrawFeesAccountConstraints {
            market: sc.market,
            fee_vault: sc.fee_vault,
            authority_quote_account,
            quote_mint: sc.quote_mint,
            authority: *authority,
            token_program: token_program_id(),
        }
        .to_account_metas(None),
    )
}

fn build_pause_market_ix(sc: &Scenario, authority: &Address) -> Instruction {
    Instruction::new_with_bytes(
        sc.program_id,
        &order_book::instruction::PauseMarket {}.data(),
        order_book::accounts::PauseMarketAccountConstraints {
            market: sc.market,
            authority: *authority,
        }
        .to_account_metas(None),
    )
}

fn build_resume_market_ix(sc: &Scenario, authority: &Address) -> Instruction {
    Instruction::new_with_bytes(
        sc.program_id,
        &order_book::instruction::ResumeMarket {}.data(),
        order_book::accounts::ResumeMarketAccountConstraints {
            market: sc.market,
            authority: *authority,
        }
        .to_account_metas(None),
    )
}

fn build_cancel_order_ix(
    sc: &Scenario,
    owner: &Address,
    market_user: Address,
    order_id: u64,
) -> Instruction {
    let order = order_pda(&sc.program_id, &sc.market, order_id);
    Instruction::new_with_bytes(
        sc.program_id,
        &order_book::instruction::CancelOrder {}.data(),
        order_book::accounts::CancelOrderAccountConstraints {
            market: sc.market,
            order_book: sc.order_book.pubkey(),
            order,
            market_user,
            owner: *owner,
        }
        .to_account_metas(None),
    )
}

fn build_settle_funds_ix(
    sc: &Scenario,
    owner: &Address,
    market_user: Address,
    user_base_account: Address,
    user_quote_account: Address,
) -> Instruction {
    Instruction::new_with_bytes(
        sc.program_id,
        &order_book::instruction::SettleFunds {}.data(),
        order_book::accounts::SettleFundsAccountConstraints {
            market: sc.market,
            market_user,
            base_vault: sc.base_vault,
            quote_vault: sc.quote_vault,
            user_base_account,
            user_quote_account,
            base_mint: sc.base_mint,
            quote_mint: sc.quote_mint,
            owner: *owner,
            token_program: token_program_id(),
        }
        .to_account_metas(None),
    )
}

fn build_close_order_ix(sc: &Scenario, owner: &Address, order_id: u64) -> Instruction {
    let order = order_pda(&sc.program_id, &sc.market, order_id);
    Instruction::new_with_bytes(
        sc.program_id,
        &order_book::instruction::CloseOrder {}.data(),
        order_book::accounts::CloseOrderAccountConstraints {
            market: sc.market,
            order,
            owner: *owner,
        }
        .to_account_metas(None),
    )
}

fn build_close_market_user_ix(sc: &Scenario, owner: &Address, market_user: Address) -> Instruction {
    Instruction::new_with_bytes(
        sc.program_id,
        &order_book::instruction::CloseMarketUser {}.data(),
        order_book::accounts::CloseMarketUserAccountConstraints {
            market: sc.market,
            market_user,
            owner: *owner,
        }
        .to_account_metas(None),
    )
}

// Convenience: run `initialize_market` with the shared test parameters and
// both user-account creations so tests that just want a ready-to-trade
// market do not have to repeat the boilerplate.
fn initialize_market_and_users(sc: &mut Scenario) {
    // Allocate the OrderBook account first - it has to exist (owned by the
    // program, zero-initialized) before initialize_market's `#[account(zero)]`
    // check passes.
    let create_ix = build_create_order_book_account_ix(sc, &sc.authority.pubkey());
    let init_ix = build_initialize_market_ix(
        sc,
        FEE_BASIS_POINTS,
        TICK_SIZE,
        BASE_LOT_SIZE,
        QUOTE_LOT_SIZE,
        MIN_ORDER_SIZE,
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![create_ix, init_ix],
        &[&sc.authority, &sc.order_book],
        &sc.authority.pubkey(),
        None,
    )
    .unwrap();

    let buyer_ix = build_initialize_market_user_ix(sc, &sc.buyer.pubkey());
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![buyer_ix],
        &[&sc.buyer],
        &sc.buyer.pubkey(),
        None,
    )
    .unwrap();

    let seller_ix = build_initialize_market_user_ix(sc, &sc.seller.pubkey());
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![seller_ix],
        &[&sc.seller],
        &sc.seller.pubkey(),
        None,
    )
    .unwrap();
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn initialize_market_sets_market_and_order_book() {
    let mut sc = full_setup();

    let create_ix = build_create_order_book_account_ix(&sc, &sc.authority.pubkey());
    let ix = build_initialize_market_ix(
        &sc,
        FEE_BASIS_POINTS,
        TICK_SIZE,
        BASE_LOT_SIZE,
        QUOTE_LOT_SIZE,
        MIN_ORDER_SIZE,
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![create_ix, ix],
        &[&sc.authority, &sc.order_book],
        &sc.authority.pubkey(),
        None,
    )
    .unwrap();

    // The market PDA is owned by the program and non-empty.
    let market_account = sc.svm.get_account(&sc.market).expect("market PDA missing");
    assert_eq!(market_account.owner, sc.program_id);
    assert!(!market_account.data.is_empty());
    // The market records its creator as its authority, and the creator's
    // market id.
    assert_eq!(
        read_market_authority(&sc.svm, &sc.market),
        sc.authority.pubkey()
    );
    assert_eq!(read_market_id(&sc.svm, &sc.market), MARKET_ID);

    let order_book_account = sc
        .svm
        .get_account(&sc.order_book.pubkey())
        .expect("order book account missing");
    assert_eq!(order_book_account.owner, sc.program_id);
    // The 8-byte discriminator should now be set (init handler ran).
    assert_eq!(
        &order_book_account.data[..8],
        order_book::state::OrderBook::DISCRIMINATOR
    );

    // Vaults were created with the market as authority; easiest check is
    // simply that they exist with a zero balance.
    assert_eq!(
        get_token_account_balance(&sc.svm, &sc.base_vault).unwrap(),
        0
    );
    assert_eq!(
        get_token_account_balance(&sc.svm, &sc.quote_vault).unwrap(),
        0
    );
}

// ---------------------------------------------------------------------------
// Open market creation: any wallet can create a market, and the market's
// address includes the creator and a number the creator picks.
// ---------------------------------------------------------------------------

// Byte offsets into a Market account. Layout (see state/market.rs):
//   8  discriminator
//   32 authority
//   32 base_mint, 32 quote_mint
//   32 base_vault, 32 quote_vault, 32 fee_vault
//   32 order_book
//   2  fee_basis_points
//   8  tick_size, 8 base_lot_size, 8 quote_lot_size, 8 min_order_size
//   1  is_active
//   8  market_id
//   1  bump
const MARKET_AUTHORITY_OFFSET: usize = 8;
const MARKET_FEE_BASIS_POINTS_OFFSET: usize = 8 + 32 * 7;
const MARKET_IS_ACTIVE_OFFSET: usize = MARKET_FEE_BASIS_POINTS_OFFSET + 2 + 8 * 4;
const MARKET_ID_OFFSET: usize = MARKET_IS_ACTIVE_OFFSET + 1;

// The taker fee Mallory sets on her own markets: 100%.
const MALLORY_FEE_BASIS_POINTS: u16 = 10_000;

fn read_market_authority(svm: &LiteSVM, market: &Address) -> Address {
    let account = svm.get_account(market).expect("market exists");
    let bytes: [u8; 32] = account.data[MARKET_AUTHORITY_OFFSET..MARKET_AUTHORITY_OFFSET + 32]
        .try_into()
        .unwrap();
    Address::from(bytes)
}

fn read_market_fee_basis_points(svm: &LiteSVM, market: &Address) -> u16 {
    let account = svm.get_account(market).expect("market exists");
    u16::from_le_bytes(
        account.data[MARKET_FEE_BASIS_POINTS_OFFSET..MARKET_FEE_BASIS_POINTS_OFFSET + 2]
            .try_into()
            .unwrap(),
    )
}

fn read_market_is_active(svm: &LiteSVM, market: &Address) -> bool {
    let account = svm.get_account(market).expect("market exists");
    account.data[MARKET_IS_ACTIVE_OFFSET] == 1
}

fn read_market_id(svm: &LiteSVM, market: &Address) -> u64 {
    let account = svm.get_account(market).expect("market exists");
    u64::from_le_bytes(
        account.data[MARKET_ID_OFFSET..MARKET_ID_OFFSET + 8]
            .try_into()
            .unwrap(),
    )
}

/// `creator` creates a market for the scenario's token pair under
/// `market_id`, with a new order book account, in one transaction. Returns
/// the market's address, or the failure text when the transaction fails.
fn create_market_as(
    sc: &mut Scenario,
    creator: &Keypair,
    market_id: u64,
    fee_basis_points: u16,
) -> Result<Address, String> {
    let order_book = Keypair::new();
    let rent_lamports = sc
        .svm
        .minimum_balance_for_rent_exemption(ORDER_BOOK_ACCOUNT_SIZE as usize);
    let create_order_book_instruction = system_instruction::create_account(
        &creator.pubkey(),
        &order_book.pubkey(),
        rent_lamports,
        ORDER_BOOK_ACCOUNT_SIZE,
        &sc.program_id,
    );
    let initialize_market_instruction = build_initialize_market_ix_as(
        sc,
        &creator.pubkey(),
        market_id,
        &order_book.pubkey(),
        fee_basis_points,
        TICK_SIZE,
        BASE_LOT_SIZE,
        QUOTE_LOT_SIZE,
        MIN_ORDER_SIZE,
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![create_order_book_instruction, initialize_market_instruction],
        &[creator, &order_book],
        &creator.pubkey(),
        None,
    )
    .map_err(|error| format!("{error:?}"))?;
    Ok(market_pda(
        &sc.program_id,
        &sc.base_mint,
        &sc.quote_mint,
        &creator.pubkey(),
        market_id,
    ))
}

/// Mallory creates a market for a token pair first, with a 100% taker fee,
/// under the same market id Alice is about to use. Alice then creates her
/// market for the same pair with that id. Both succeed and the two markets
/// have different addresses, because each address includes its creator. Each
/// market records its own creator as authority and its own fee, so Mallory
/// going first changed nothing about Alice's market.
#[test]
fn each_creator_gets_their_own_market_for_a_pair() {
    let mut sc = full_setup();
    let alice = create_wallet(&mut sc.svm, 10_000_000_000).unwrap();
    let mallory = create_wallet(&mut sc.svm, 10_000_000_000).unwrap();

    let mallory_market = create_market_as(&mut sc, &mallory, MARKET_ID, MALLORY_FEE_BASIS_POINTS)
        .expect("Mallory creates her market");
    let alice_market = create_market_as(&mut sc, &alice, MARKET_ID, FEE_BASIS_POINTS)
        .expect("Alice creates her market after Mallory created one for the same pair and id");

    assert_ne!(alice_market, mallory_market);

    assert_eq!(
        read_market_authority(&sc.svm, &alice_market),
        alice.pubkey()
    );
    assert_eq!(
        read_market_fee_basis_points(&sc.svm, &alice_market),
        FEE_BASIS_POINTS
    );
    assert_eq!(read_market_id(&sc.svm, &alice_market), MARKET_ID);

    assert_eq!(
        read_market_authority(&sc.svm, &mallory_market),
        mallory.pubkey()
    );
    assert_eq!(
        read_market_fee_basis_points(&sc.svm, &mallory_market),
        MALLORY_FEE_BASIS_POINTS
    );
    assert_eq!(read_market_id(&sc.svm, &mallory_market), MARKET_ID);
}

/// Alice creates two markets for the same token pair by picking a different
/// market id for the second. They have different addresses, and each records
/// its own id and fee.
#[test]
fn one_creator_can_create_two_markets_for_a_pair() {
    const SECOND_MARKET_ID: u64 = MARKET_ID + 1;
    const SECOND_FEE_BASIS_POINTS: u16 = 25;

    let mut sc = full_setup();
    let alice = create_wallet(&mut sc.svm, 10_000_000_000).unwrap();

    let first_market = create_market_as(&mut sc, &alice, MARKET_ID, FEE_BASIS_POINTS)
        .expect("Alice creates her first market");
    let second_market =
        create_market_as(&mut sc, &alice, SECOND_MARKET_ID, SECOND_FEE_BASIS_POINTS)
            .expect("Alice creates a second market for the same pair");

    assert_ne!(first_market, second_market);
    for (market, market_id, fee_basis_points) in [
        (first_market, MARKET_ID, FEE_BASIS_POINTS),
        (second_market, SECOND_MARKET_ID, SECOND_FEE_BASIS_POINTS),
    ] {
        assert_eq!(read_market_authority(&sc.svm, &market), alice.pubkey());
        assert_eq!(read_market_id(&sc.svm, &market), market_id);
        assert_eq!(
            read_market_fee_basis_points(&sc.svm, &market),
            fee_basis_points
        );
    }
}

/// Alice creates a market, then sends `initialize_market` again for the same
/// pair and market id, with a new order book account and a different fee.
/// The market's address is already taken, so the System Program refuses to
/// create it again, and the first market keeps its fee.
#[test]
fn creating_the_same_market_twice_fails() {
    let mut sc = full_setup();
    let alice = create_wallet(&mut sc.svm, 10_000_000_000).unwrap();

    let market = create_market_as(&mut sc, &alice, MARKET_ID, FEE_BASIS_POINTS)
        .expect("Alice creates her market");

    let error = create_market_as(&mut sc, &alice, MARKET_ID, MALLORY_FEE_BASIS_POINTS)
        .expect_err("the same creator, pair and market id created a second market");
    assert_account_already_in_use(&error, &market);
    assert_eq!(
        read_market_fee_basis_points(&sc.svm, &market),
        FEE_BASIS_POINTS
    );
}

/// Maria's market and Mallory's market are for the same token pair and use
/// the same market id. Mallory is the authority of her own market only: when
/// she signs `pause_market` or `withdraw_fees` for Maria's market she gets
/// `NotMarketAuthority`, and Maria's market keeps taking orders. Pausing her
/// own market works and leaves Maria's active.
#[test]
fn creator_of_one_market_is_not_the_authority_of_another() {
    let mut sc = full_setup();
    initialize_market_and_users(&mut sc);
    let mallory = create_wallet(&mut sc.svm, 10_000_000_000).unwrap();
    let mallory_market = create_market_as(&mut sc, &mallory, MARKET_ID, MALLORY_FEE_BASIS_POINTS)
        .expect("Mallory creates her market");
    let mallory_quote_account = create_associated_token_account(
        &mut sc.svm,
        &mallory.pubkey(),
        &sc.quote_mint,
        &sc.payer,
        None,
    )
    .unwrap();

    let pause_ix = build_pause_market_ix(&sc, &mallory.pubkey());
    let error = send_market_switch(&mut sc.svm, pause_ix, &mallory)
        .expect_err("Mallory paused Maria's market");
    assert_fails_with(&error, order_book::errors::ErrorCode::NotMarketAuthority);

    let withdraw_ix = build_withdraw_fees_ix(&sc, &mallory.pubkey(), mallory_quote_account);
    let error = send_market_switch(&mut sc.svm, withdraw_ix, &mallory)
        .expect_err("Mallory withdrew the fees of Maria's market");
    assert_fails_with(&error, order_book::errors::ErrorCode::NotMarketAuthority);

    // Maria's market is still open: the seller's ask goes through.
    assert!(read_market_is_active(&sc.svm, &sc.market));
    place_pause_ask(&mut sc).unwrap();

    // Mallory pauses her own market. Maria's stays active.
    let mut pause_own_ix = build_pause_market_ix(&sc, &mallory.pubkey());
    for account in pause_own_ix.accounts.iter_mut() {
        if account.pubkey == sc.market {
            account.pubkey = mallory_market;
        }
    }
    send_market_switch(&mut sc.svm, pause_own_ix, &mallory).expect("Mallory pauses her own market");
    assert!(!read_market_is_active(&sc.svm, &mallory_market));
    assert!(read_market_is_active(&sc.svm, &sc.market));
}

#[test]
fn initialize_market_user_tracks_market_and_owner() {
    let mut sc = full_setup();

    let create_ix = build_create_order_book_account_ix(&sc, &sc.authority.pubkey());
    let init_ix = build_initialize_market_ix(
        &sc,
        FEE_BASIS_POINTS,
        TICK_SIZE,
        BASE_LOT_SIZE,
        QUOTE_LOT_SIZE,
        MIN_ORDER_SIZE,
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![create_ix, init_ix],
        &[&sc.authority, &sc.order_book],
        &sc.authority.pubkey(),
        None,
    )
    .unwrap();

    let create_ix = build_initialize_market_user_ix(&sc, &sc.buyer.pubkey());
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![create_ix],
        &[&sc.buyer],
        &sc.buyer.pubkey(),
        None,
    )
    .unwrap();

    let market_user = sc
        .svm
        .get_account(&sc.buyer_market_user)
        .expect("user account PDA missing");
    assert_eq!(market_user.owner, sc.program_id);
}

#[test]
fn place_bid_moves_quote_into_vault() {
    let mut sc = full_setup();
    initialize_market_and_users(&mut sc);

    // The first order ever placed gets id = 1 (see initialize_market.rs).
    let bid_order_id = 1u64;
    let ix = build_place_order_ix(
        &sc,
        &sc.buyer,
        sc.buyer_market_user,
        sc.buyer_base_ata,
        sc.buyer_quote_ata,
        order_book::state::OrderSide::Bid,
        bid_order_id,
        BID_PRICE,
        BID_QUANTITY,
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![ix],
        &[&sc.buyer],
        &sc.buyer.pubkey(),
        None,
    )
    .unwrap();

    // A bid locks price * quantity * quote_lot_size raw quote tokens.
    let locked_quote = BID_PRICE * BID_QUANTITY * QUOTE_LOT_SIZE;
    assert_eq!(
        get_token_account_balance(&sc.svm, &sc.quote_vault).unwrap(),
        locked_quote
    );
    // Buyer's quote ATA dropped by exactly that.
    assert_eq!(
        get_token_account_balance(&sc.svm, &sc.buyer_quote_ata).unwrap(),
        TRADER_STARTING_BALANCE - locked_quote
    );
    // Base vault untouched - bids never move base tokens.
    assert_eq!(
        get_token_account_balance(&sc.svm, &sc.base_vault).unwrap(),
        0
    );

    // Order PDA exists and is owned by the program.
    let order_account = sc
        .svm
        .get_account(&order_pda(&sc.program_id, &sc.market, bid_order_id))
        .expect("order PDA missing");
    assert_eq!(order_account.owner, sc.program_id);
}

#[test]
fn place_ask_moves_base_into_vault() {
    let mut sc = full_setup();
    initialize_market_and_users(&mut sc);

    let ask_order_id = 1u64;
    let ix = build_place_order_ix(
        &sc,
        &sc.seller,
        sc.seller_market_user,
        sc.seller_base_ata,
        sc.seller_quote_ata,
        order_book::state::OrderSide::Ask,
        ask_order_id,
        ASK_PRICE,
        ASK_QUANTITY,
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![ix],
        &[&sc.seller],
        &sc.seller.pubkey(),
        None,
    )
    .unwrap();

    // An ask locks quantity * base_lot_size raw base tokens in the base vault.
    assert_eq!(
        get_token_account_balance(&sc.svm, &sc.base_vault).unwrap(),
        ASK_QUANTITY * BASE_LOT_SIZE
    );
    assert_eq!(
        get_token_account_balance(&sc.svm, &sc.seller_base_ata).unwrap(),
        TRADER_STARTING_BALANCE - ASK_QUANTITY * BASE_LOT_SIZE
    );
    assert_eq!(
        get_token_account_balance(&sc.svm, &sc.quote_vault).unwrap(),
        0
    );
}

#[test]
fn place_order_rejects_zero_price() {
    let mut sc = full_setup();
    initialize_market_and_users(&mut sc);

    let order_id = 1u64;
    let ix = build_place_order_ix(
        &sc,
        &sc.buyer,
        sc.buyer_market_user,
        sc.buyer_base_ata,
        sc.buyer_quote_ata,
        order_book::state::OrderSide::Bid,
        order_id,
        // Price 0 trips InvalidPrice before tick-size is even considered.
        0,
        BID_QUANTITY,
    );
    let error = failure_text(
        &mut sc.svm,
        vec![ix],
        &[&sc.buyer],
        &sc.buyer.pubkey(),
        "order at price 0 must be rejected",
    );
    assert_fails_with(&error, order_book::errors::ErrorCode::InvalidPrice);
}

#[test]
fn place_order_rejects_unaligned_tick() {
    let mut sc = full_setup();

    // Override default TICK_SIZE for this test so we can place a mis-aligned
    // price and see the tick check fire.
    let unusual_tick_size: u64 = 50;
    let create_ix = build_create_order_book_account_ix(&sc, &sc.authority.pubkey());
    let init_ix = build_initialize_market_ix(
        &sc,
        FEE_BASIS_POINTS,
        unusual_tick_size,
        BASE_LOT_SIZE,
        QUOTE_LOT_SIZE,
        MIN_ORDER_SIZE,
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![create_ix, init_ix],
        &[&sc.authority, &sc.order_book],
        &sc.authority.pubkey(),
        None,
    )
    .unwrap();

    let create_ix = build_initialize_market_user_ix(&sc, &sc.buyer.pubkey());
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![create_ix],
        &[&sc.buyer],
        &sc.buyer.pubkey(),
        None,
    )
    .unwrap();

    // 75 is not a multiple of 50 - must be rejected by the tick check.
    let unaligned_price: u64 = 75;
    let ix = build_place_order_ix(
        &sc,
        &sc.buyer,
        sc.buyer_market_user,
        sc.buyer_base_ata,
        sc.buyer_quote_ata,
        order_book::state::OrderSide::Bid,
        1,
        unaligned_price,
        BID_QUANTITY,
    );
    let error = failure_text(
        &mut sc.svm,
        vec![ix],
        &[&sc.buyer],
        &sc.buyer.pubkey(),
        "unaligned price must be rejected by tick check",
    );
    assert_fails_with(&error, order_book::errors::ErrorCode::InvalidTickSize);
}

#[test]
fn place_order_rejects_below_min_order_size() {
    let mut sc = full_setup();

    // Force a higher min_order_size so we can place an order below it.
    let elevated_min_order_size: u64 = 10;
    let create_ix = build_create_order_book_account_ix(&sc, &sc.authority.pubkey());
    let init_ix = build_initialize_market_ix(
        &sc,
        FEE_BASIS_POINTS,
        TICK_SIZE,
        BASE_LOT_SIZE,
        QUOTE_LOT_SIZE,
        elevated_min_order_size,
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![create_ix, init_ix],
        &[&sc.authority, &sc.order_book],
        &sc.authority.pubkey(),
        None,
    )
    .unwrap();

    let create_ix = build_initialize_market_user_ix(&sc, &sc.seller.pubkey());
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![create_ix],
        &[&sc.seller],
        &sc.seller.pubkey(),
        None,
    )
    .unwrap();

    let too_small_quantity: u64 = 1;
    let ix = build_place_order_ix(
        &sc,
        &sc.seller,
        sc.seller_market_user,
        sc.seller_base_ata,
        sc.seller_quote_ata,
        order_book::state::OrderSide::Ask,
        1,
        ASK_PRICE,
        too_small_quantity,
    );
    let error = failure_text(
        &mut sc.svm,
        vec![ix],
        &[&sc.seller],
        &sc.seller.pubkey(),
        "quantity below min_order_size must be rejected",
    );
    assert_fails_with(&error, order_book::errors::ErrorCode::BelowMinOrderSize);
}

#[test]
fn cancel_ask_credits_unsettled_base() {
    let mut sc = full_setup();
    initialize_market_and_users(&mut sc);

    // Seller places an ask, then cancels it. The full locked base should be
    // credited to unsettled_base (no settlement yet).
    let ask_order_id = 1u64;
    let place_ix = build_place_order_ix(
        &sc,
        &sc.seller,
        sc.seller_market_user,
        sc.seller_base_ata,
        sc.seller_quote_ata,
        order_book::state::OrderSide::Ask,
        ask_order_id,
        ASK_PRICE,
        ASK_QUANTITY,
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![place_ix],
        &[&sc.seller],
        &sc.seller.pubkey(),
        None,
    )
    .unwrap();

    let cancel_ix = build_cancel_order_ix(
        &sc,
        &sc.seller.pubkey(),
        sc.seller_market_user,
        ask_order_id,
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![cancel_ix],
        &[&sc.seller],
        &sc.seller.pubkey(),
        None,
    )
    .unwrap();

    // Funds are still in the vault - cancel does not move tokens, it only
    // updates the unsettled balance. Settlement is a separate step.
    assert_eq!(
        get_token_account_balance(&sc.svm, &sc.base_vault).unwrap(),
        ASK_QUANTITY * BASE_LOT_SIZE
    );
    // Seller's ATA hasn't received anything back yet.
    assert_eq!(
        get_token_account_balance(&sc.svm, &sc.seller_base_ata).unwrap(),
        TRADER_STARTING_BALANCE - ASK_QUANTITY * BASE_LOT_SIZE
    );
}

#[test]
fn cancel_order_rejects_non_owner() {
    let mut sc = full_setup();
    initialize_market_and_users(&mut sc);

    // Buyer places a bid; seller tries to cancel it using their own user
    // account. The program's `order.owner == signer` check must reject.
    let bid_order_id = 1u64;
    let place_ix = build_place_order_ix(
        &sc,
        &sc.buyer,
        sc.buyer_market_user,
        sc.buyer_base_ata,
        sc.buyer_quote_ata,
        order_book::state::OrderSide::Bid,
        bid_order_id,
        BID_PRICE,
        BID_QUANTITY,
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![place_ix],
        &[&sc.buyer],
        &sc.buyer.pubkey(),
        None,
    )
    .unwrap();

    let attack_ix = build_cancel_order_ix(
        &sc,
        &sc.seller.pubkey(),
        sc.seller_market_user,
        bid_order_id,
    );
    let error = failure_text(
        &mut sc.svm,
        vec![attack_ix],
        &[&sc.seller],
        &sc.seller.pubkey(),
        "non-owner must not be able to cancel an order",
    );
    assert_fails_with(&error, order_book::errors::ErrorCode::Unauthorized);
}

#[test]
fn settle_funds_moves_unsettled_base_to_user() {
    let mut sc = full_setup();
    initialize_market_and_users(&mut sc);

    // Seller places + cancels an ask → credits unsettled_base.
    let ask_order_id = 1u64;
    let place_ix = build_place_order_ix(
        &sc,
        &sc.seller,
        sc.seller_market_user,
        sc.seller_base_ata,
        sc.seller_quote_ata,
        order_book::state::OrderSide::Ask,
        ask_order_id,
        ASK_PRICE,
        ASK_QUANTITY,
    );
    let cancel_ix = build_cancel_order_ix(
        &sc,
        &sc.seller.pubkey(),
        sc.seller_market_user,
        ask_order_id,
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![place_ix, cancel_ix],
        &[&sc.seller],
        &sc.seller.pubkey(),
        None,
    )
    .unwrap();

    let settle_ix = build_settle_funds_ix(
        &sc,
        &sc.seller.pubkey(),
        sc.seller_market_user,
        sc.seller_base_ata,
        sc.seller_quote_ata,
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![settle_ix],
        &[&sc.seller],
        &sc.seller.pubkey(),
        None,
    )
    .unwrap();

    // Vault drained, seller got their base tokens back in full.
    assert_eq!(
        get_token_account_balance(&sc.svm, &sc.base_vault).unwrap(),
        0
    );
    assert_eq!(
        get_token_account_balance(&sc.svm, &sc.seller_base_ata).unwrap(),
        TRADER_STARTING_BALANCE
    );
}

#[test]
fn cancel_and_settle_bid_refunds_full_quote() {
    let mut sc = full_setup();
    initialize_market_and_users(&mut sc);

    let bid_order_id = 1u64;
    let place_ix = build_place_order_ix(
        &sc,
        &sc.buyer,
        sc.buyer_market_user,
        sc.buyer_base_ata,
        sc.buyer_quote_ata,
        order_book::state::OrderSide::Bid,
        bid_order_id,
        BID_PRICE,
        BID_QUANTITY,
    );
    let cancel_ix =
        build_cancel_order_ix(&sc, &sc.buyer.pubkey(), sc.buyer_market_user, bid_order_id);
    let settle_ix = build_settle_funds_ix(
        &sc,
        &sc.buyer.pubkey(),
        sc.buyer_market_user,
        sc.buyer_base_ata,
        sc.buyer_quote_ata,
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![place_ix, cancel_ix, settle_ix],
        &[&sc.buyer],
        &sc.buyer.pubkey(),
        None,
    )
    .unwrap();

    // Vault drained, buyer got the full price*quantity of quote back.
    assert_eq!(
        get_token_account_balance(&sc.svm, &sc.quote_vault).unwrap(),
        0
    );
    assert_eq!(
        get_token_account_balance(&sc.svm, &sc.buyer_quote_ata).unwrap(),
        TRADER_STARTING_BALANCE
    );
}

// The fee-drain attack on settle_funds: the fee vault has the same mint and
// the same authority as the quote vault, so a caller who passes
// `market.fee_vault` where `quote_vault` belongs would be paid accumulated
// taker fees against their own unsettled_quote credit. The constraint
// `address = market.quote_vault @ ErrorCode::InvalidQuoteVault` on the
// `quote_vault` field refuses the call with `InvalidQuoteVault`
// before any transfer runs.
#[test]
fn settle_funds_rejects_fee_vault_substituted_for_quote_vault() {
    let mut sc = full_setup();
    initialize_market_and_users(&mut sc);

    // Earn the buyer some unsettled_quote: place a bid (locks quote in
    // the real quote_vault) and immediately cancel it (credits the
    // buyer's unsettled_quote). settle_funds would normally drain the
    // quote_vault to the buyer's ATA.
    let bid_order_id = 1u64;
    let place_ix = build_place_order_ix(
        &sc,
        &sc.buyer,
        sc.buyer_market_user,
        sc.buyer_base_ata,
        sc.buyer_quote_ata,
        order_book::state::OrderSide::Bid,
        bid_order_id,
        BID_PRICE,
        BID_QUANTITY,
    );
    let cancel_ix =
        build_cancel_order_ix(&sc, &sc.buyer.pubkey(), sc.buyer_market_user, bid_order_id);
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![place_ix, cancel_ix],
        &[&sc.buyer],
        &sc.buyer.pubkey(),
        None,
    )
    .unwrap();

    // Build a settle_funds ix but swap fee_vault in for quote_vault.
    // Everything else (base_vault, mints, user accounts, owner) stays
    // correct, so the only thing that should reject this is the new
    // address constraint tying the vault to the market PDA.
    let attack_ix = Instruction::new_with_bytes(
        sc.program_id,
        &order_book::instruction::SettleFunds {}.data(),
        order_book::accounts::SettleFundsAccountConstraints {
            market: sc.market,
            market_user: sc.buyer_market_user,
            base_vault: sc.base_vault,
            // Attack: route the quote-side transfer at the fee_vault.
            quote_vault: sc.fee_vault,
            user_base_account: sc.buyer_base_ata,
            user_quote_account: sc.buyer_quote_ata,
            base_mint: sc.base_mint,
            quote_mint: sc.quote_mint,
            owner: sc.buyer.pubkey(),
            token_program: token_program_id(),
        }
        .to_account_metas(None),
    );

    let error = failure_text(
        &mut sc.svm,
        vec![attack_ix],
        &[&sc.buyer],
        &sc.buyer.pubkey(),
        "settle_funds must reject fee_vault substituted for quote_vault",
    );
    assert_fails_with(&error, order_book::errors::ErrorCode::InvalidQuoteVault);
}

#[test]
fn initialize_market_rejects_zero_tick_size() {
    let mut sc = full_setup();

    let zero_tick_size: u64 = 0;
    let create_ix = build_create_order_book_account_ix(&sc, &sc.authority.pubkey());
    let ix = build_initialize_market_ix(
        &sc,
        FEE_BASIS_POINTS,
        zero_tick_size,
        BASE_LOT_SIZE,
        QUOTE_LOT_SIZE,
        MIN_ORDER_SIZE,
    );
    let error = failure_text(
        &mut sc.svm,
        vec![create_ix, ix],
        &[&sc.authority, &sc.order_book],
        &sc.authority.pubkey(),
        "tick_size == 0 must be rejected",
    );
    assert_fails_with(&error, order_book::errors::ErrorCode::InvalidTickSize);
}

#[test]
fn initialize_market_rejects_zero_base_lot_size() {
    let mut sc = full_setup();

    let create_ix = build_create_order_book_account_ix(&sc, &sc.authority.pubkey());
    let ix = build_initialize_market_ix(
        &sc,
        FEE_BASIS_POINTS,
        TICK_SIZE,
        0,
        QUOTE_LOT_SIZE,
        MIN_ORDER_SIZE,
    );
    let error = failure_text(
        &mut sc.svm,
        vec![create_ix, ix],
        &[&sc.authority, &sc.order_book],
        &sc.authority.pubkey(),
        "base_lot_size == 0 must be rejected",
    );
    assert_fails_with(&error, order_book::errors::ErrorCode::InvalidBaseLotSize);
}

#[test]
fn initialize_market_rejects_zero_quote_lot_size() {
    let mut sc = full_setup();

    let create_ix = build_create_order_book_account_ix(&sc, &sc.authority.pubkey());
    let ix = build_initialize_market_ix(
        &sc,
        FEE_BASIS_POINTS,
        TICK_SIZE,
        BASE_LOT_SIZE,
        0,
        MIN_ORDER_SIZE,
    );
    let error = failure_text(
        &mut sc.svm,
        vec![create_ix, ix],
        &[&sc.authority, &sc.order_book],
        &sc.authority.pubkey(),
        "quote_lot_size == 0 must be rejected",
    );
    assert_fails_with(&error, order_book::errors::ErrorCode::InvalidQuoteLotSize);
}

#[test]
fn initialize_market_rejects_oversized_fee() {
    let mut sc = full_setup();

    // 10_000 bps == 100% is the cap; anything higher must fail.
    let over_cap_fee_basis_points: u16 = 10_001;
    let create_ix = build_create_order_book_account_ix(&sc, &sc.authority.pubkey());
    let ix = build_initialize_market_ix(
        &sc,
        over_cap_fee_basis_points,
        TICK_SIZE,
        BASE_LOT_SIZE,
        QUOTE_LOT_SIZE,
        MIN_ORDER_SIZE,
    );
    let error = failure_text(
        &mut sc.svm,
        vec![create_ix, ix],
        &[&sc.authority, &sc.order_book],
        &sc.authority.pubkey(),
        "fee_basis_points above 10_000 must be rejected",
    );
    assert_fails_with(&error, order_book::errors::ErrorCode::InvalidFeeBasisPoints);
}

// ---------------------------------------------------------------------------
// Matching-engine tests
//
// These exercise the price-time priority crossing logic added to place_order.
// Constants are named per-test (rather than shared at the top of the file)
// so each test reads self-contained and the maths is easy to follow.
// ---------------------------------------------------------------------------

// MarketUser field offsets after the 8-byte Anchor discriminator. Layout
// (see programs/order_book/src/state/market_user.rs):
//   market: Address         (32)
//   owner:  Address         (32)
//   unsettled_base: u64    (8)
//   unsettled_quote: u64   (8)
//   ...
// Borsh-decoding manually (rather than pulling MarketUser via try_from)
// keeps the tests readable and side-steps rent-checked deserialise paths.
const USER_ACCOUNT_UNSETTLED_BASE_OFFSET: usize = 8 + 32 + 32;
const USER_ACCOUNT_UNSETTLED_QUOTE_OFFSET: usize = USER_ACCOUNT_UNSETTLED_BASE_OFFSET + 8;

// Order layout after 8-byte discriminator (see state/order.rs):
//   market: Address                      (32)
//   owner:  Address                      (32)
//   order_id: u64                       (8)
//   side: u8 (Borsh-encoded enum tag)   (1)
//   price: u64                          (8)
//   original_quantity: u64              (8)
//   filled_quantity: u64                (8)
const ORDER_FILLED_QUANTITY_OFFSET: usize = 8 + 32 + 32 + 8 + 1 + 8 + 8;
const ORDER_STATUS_OFFSET: usize = ORDER_FILLED_QUANTITY_OFFSET + 8;
const ORDER_STATUS_OPEN: u8 = 0;
const ORDER_STATUS_PARTIALLY_FILLED: u8 = 1;
const ORDER_STATUS_FILLED: u8 = 2;

fn read_user_unsettled(svm: &LiteSVM, market_user: &Address) -> (u64, u64) {
    let data = svm
        .get_account(market_user)
        .expect("user account missing")
        .data
        .clone();
    let base = u64::from_le_bytes(
        data[USER_ACCOUNT_UNSETTLED_BASE_OFFSET..USER_ACCOUNT_UNSETTLED_BASE_OFFSET + 8]
            .try_into()
            .unwrap(),
    );
    let quote = u64::from_le_bytes(
        data[USER_ACCOUNT_UNSETTLED_QUOTE_OFFSET..USER_ACCOUNT_UNSETTLED_QUOTE_OFFSET + 8]
            .try_into()
            .unwrap(),
    );
    (base, quote)
}

fn read_order_fill_and_status(svm: &LiteSVM, order: &Address) -> (u64, u8) {
    let data = svm
        .get_account(order)
        .expect("order account missing")
        .data
        .clone();
    let filled = u64::from_le_bytes(
        data[ORDER_FILLED_QUANTITY_OFFSET..ORDER_FILLED_QUANTITY_OFFSET + 8]
            .try_into()
            .unwrap(),
    );
    let status = data[ORDER_STATUS_OFFSET];
    (filled, status)
}

#[test]
fn taker_bid_fully_crosses_best_ask() {
    // Seller rests an ask, buyer's bid fully eats it. Check base flows to
    // buyer's unsettled_base, quote net-of-fee flows to seller's
    // unsettled_quote, and fee_vault receives the expected bps.
    let mut sc = full_setup();
    initialize_market_and_users(&mut sc);

    const MAKER_ASK_ID: u64 = 1;
    // 1000 * 100 = 100_000 quote flows, and 100_000 * 10 bps / 10_000 = 100
    // fee - big enough to be non-zero after integer division, tiny enough
    // that trader starting balances easily cover it.
    const PRICE: u64 = 1000;
    const QUANTITY: u64 = 100;
    const EXPECTED_GROSS_QUOTE: u64 = PRICE * QUANTITY * QUOTE_LOT_SIZE;
    const EXPECTED_FEE: u64 = EXPECTED_GROSS_QUOTE * FEE_BASIS_POINTS as u64 / 10_000;
    const EXPECTED_NET_TO_MAKER: u64 = EXPECTED_GROSS_QUOTE - EXPECTED_FEE;

    // Seller posts the resting ask.
    let maker_ask_ix = build_place_order_ix(
        &sc,
        &sc.seller,
        sc.seller_market_user,
        sc.seller_base_ata,
        sc.seller_quote_ata,
        order_book::state::OrderSide::Ask,
        MAKER_ASK_ID,
        PRICE,
        QUANTITY,
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![maker_ask_ix],
        &[&sc.seller],
        &sc.seller.pubkey(),
        None,
    )
    .unwrap();

    // Buyer's taker bid at the same price, same qty - fully crosses.
    const TAKER_BID_ID: u64 = 2;
    let taker_bid_ix = build_place_order_with_makers_ix(
        &sc,
        &sc.buyer,
        sc.buyer_market_user,
        sc.buyer_base_ata,
        sc.buyer_quote_ata,
        order_book::state::OrderSide::Bid,
        TAKER_BID_ID,
        PRICE,
        QUANTITY,
        &[(MAKER_ASK_ID, sc.seller_market_user)],
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![taker_bid_ix],
        &[&sc.buyer],
        &sc.buyer.pubkey(),
        None,
    )
    .unwrap();

    // Fee vault received exactly fee_bps of the gross.
    assert_eq!(
        get_token_account_balance(&sc.svm, &sc.fee_vault).unwrap(),
        EXPECTED_FEE
    );

    let (buyer_base, buyer_quote) = read_user_unsettled(&sc.svm, &sc.buyer_market_user);
    assert_eq!(buyer_base, QUANTITY * BASE_LOT_SIZE);
    // No price improvement here - buyer's limit == maker's price - so no
    // quote rebate lands in the taker's unsettled_quote.
    assert_eq!(buyer_quote, 0);

    let (_seller_base, seller_quote) = read_user_unsettled(&sc.svm, &sc.seller_market_user);
    assert_eq!(seller_quote, EXPECTED_NET_TO_MAKER);

    // The resting maker order should have been removed from the book and
    // marked Filled.
    let maker_order = order_pda(&sc.program_id, &sc.market, MAKER_ASK_ID);
    let (filled, status) = read_order_fill_and_status(&sc.svm, &maker_order);
    assert_eq!(filled, QUANTITY);
    assert_eq!(status, ORDER_STATUS_FILLED);
}

#[test]
fn taker_ask_fully_crosses_best_bid() {
    // Mirror of the bid test. Buyer rests a bid, seller's ask fully eats it.
    let mut sc = full_setup();
    initialize_market_and_users(&mut sc);

    const MAKER_BID_ID: u64 = 1;
    const PRICE: u64 = 1000;
    const QUANTITY: u64 = 100;
    const EXPECTED_GROSS_QUOTE: u64 = PRICE * QUANTITY * QUOTE_LOT_SIZE;
    const EXPECTED_FEE: u64 = EXPECTED_GROSS_QUOTE * FEE_BASIS_POINTS as u64 / 10_000;
    const EXPECTED_NET_TO_TAKER: u64 = EXPECTED_GROSS_QUOTE - EXPECTED_FEE;

    let maker_bid_ix = build_place_order_ix(
        &sc,
        &sc.buyer,
        sc.buyer_market_user,
        sc.buyer_base_ata,
        sc.buyer_quote_ata,
        order_book::state::OrderSide::Bid,
        MAKER_BID_ID,
        PRICE,
        QUANTITY,
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![maker_bid_ix],
        &[&sc.buyer],
        &sc.buyer.pubkey(),
        None,
    )
    .unwrap();

    const TAKER_ASK_ID: u64 = 2;
    let taker_ask_ix = build_place_order_with_makers_ix(
        &sc,
        &sc.seller,
        sc.seller_market_user,
        sc.seller_base_ata,
        sc.seller_quote_ata,
        order_book::state::OrderSide::Ask,
        TAKER_ASK_ID,
        PRICE,
        QUANTITY,
        &[(MAKER_BID_ID, sc.buyer_market_user)],
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![taker_ask_ix],
        &[&sc.seller],
        &sc.seller.pubkey(),
        None,
    )
    .unwrap();

    assert_eq!(
        get_token_account_balance(&sc.svm, &sc.fee_vault).unwrap(),
        EXPECTED_FEE
    );
    // Maker (buyer) received the base tokens they paid for.
    let (buyer_base, _buyer_quote) = read_user_unsettled(&sc.svm, &sc.buyer_market_user);
    assert_eq!(buyer_base, QUANTITY * BASE_LOT_SIZE);

    // Taker (seller) received the net-of-fee quote.
    let (_seller_base, seller_quote) = read_user_unsettled(&sc.svm, &sc.seller_market_user);
    assert_eq!(seller_quote, EXPECTED_NET_TO_TAKER);
}

#[test]
fn taker_partially_fills_resting_order_rest_stays_on_book() {
    // Seller rests ask qty=100. Buyer bids qty=40 at the same price.
    // The ask stays on the book with qty=60 remaining; the taker fully
    // matches and rests nothing.
    let mut sc = full_setup();
    initialize_market_and_users(&mut sc);

    const MAKER_ASK_ID: u64 = 1;
    const MAKER_ASK_QUANTITY: u64 = 100;
    const TAKER_BID_QUANTITY: u64 = 40;
    const PRICE: u64 = 1000;

    let ask_ix = build_place_order_ix(
        &sc,
        &sc.seller,
        sc.seller_market_user,
        sc.seller_base_ata,
        sc.seller_quote_ata,
        order_book::state::OrderSide::Ask,
        MAKER_ASK_ID,
        PRICE,
        MAKER_ASK_QUANTITY,
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![ask_ix],
        &[&sc.seller],
        &sc.seller.pubkey(),
        None,
    )
    .unwrap();

    const TAKER_BID_ID: u64 = 2;
    let bid_ix = build_place_order_with_makers_ix(
        &sc,
        &sc.buyer,
        sc.buyer_market_user,
        sc.buyer_base_ata,
        sc.buyer_quote_ata,
        order_book::state::OrderSide::Bid,
        TAKER_BID_ID,
        PRICE,
        TAKER_BID_QUANTITY,
        &[(MAKER_ASK_ID, sc.seller_market_user)],
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![bid_ix],
        &[&sc.buyer],
        &sc.buyer.pubkey(),
        None,
    )
    .unwrap();

    // Maker order: still PartiallyFilled, filled_quantity == TAKER_BID_QUANTITY.
    let maker_order = order_pda(&sc.program_id, &sc.market, MAKER_ASK_ID);
    let (filled, status) = read_order_fill_and_status(&sc.svm, &maker_order);
    assert_eq!(filled, TAKER_BID_QUANTITY);
    assert_eq!(status, ORDER_STATUS_PARTIALLY_FILLED);

    // Base vault still holds the un-filled portion (seller's lock, minus
    // what was delivered to the taker's unsettled_base - which never left
    // the vault, just got re-tagged as owed to the buyer).
    //
    // Total base in vault stays == MAKER_ASK_QUANTITY * BASE_LOT_SIZE, because
    // fills are bucket-accounting inside the single vault.
    assert_eq!(
        get_token_account_balance(&sc.svm, &sc.base_vault).unwrap(),
        MAKER_ASK_QUANTITY * BASE_LOT_SIZE
    );

    // Taker received TAKER_BID_QUANTITY lots = TAKER_BID_QUANTITY * BASE_LOT_SIZE raw base tokens.
    let (buyer_base, _) = read_user_unsettled(&sc.svm, &sc.buyer_market_user);
    assert_eq!(buyer_base, TAKER_BID_QUANTITY * BASE_LOT_SIZE);
}

#[test]
fn taker_partially_filled_remainder_rests_on_book() {
    // Seller rests ask qty=40. Buyer bids qty=100 at the same price.
    // Buyer eats the whole ask and the remaining 60 rests on the book as a
    // new bid.
    let mut sc = full_setup();
    initialize_market_and_users(&mut sc);

    const MAKER_ASK_ID: u64 = 1;
    const MAKER_ASK_QUANTITY: u64 = 40;
    const TAKER_BID_QUANTITY: u64 = 100;
    const PRICE: u64 = 1000;

    let ask_ix = build_place_order_ix(
        &sc,
        &sc.seller,
        sc.seller_market_user,
        sc.seller_base_ata,
        sc.seller_quote_ata,
        order_book::state::OrderSide::Ask,
        MAKER_ASK_ID,
        PRICE,
        MAKER_ASK_QUANTITY,
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![ask_ix],
        &[&sc.seller],
        &sc.seller.pubkey(),
        None,
    )
    .unwrap();

    const TAKER_BID_ID: u64 = 2;
    let bid_ix = build_place_order_with_makers_ix(
        &sc,
        &sc.buyer,
        sc.buyer_market_user,
        sc.buyer_base_ata,
        sc.buyer_quote_ata,
        order_book::state::OrderSide::Bid,
        TAKER_BID_ID,
        PRICE,
        TAKER_BID_QUANTITY,
        &[(MAKER_ASK_ID, sc.seller_market_user)],
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![bid_ix],
        &[&sc.buyer],
        &sc.buyer.pubkey(),
        None,
    )
    .unwrap();

    // Maker ask is fully filled.
    let maker_order = order_pda(&sc.program_id, &sc.market, MAKER_ASK_ID);
    let (filled, status) = read_order_fill_and_status(&sc.svm, &maker_order);
    assert_eq!(filled, MAKER_ASK_QUANTITY);
    assert_eq!(status, ORDER_STATUS_FILLED);

    // Taker's own order is PartiallyFilled with `filled_quantity` equal
    // to what the maker supplied.
    let taker_order = order_pda(&sc.program_id, &sc.market, TAKER_BID_ID);
    let (taker_filled, taker_status) = read_order_fill_and_status(&sc.svm, &taker_order);
    assert_eq!(taker_filled, MAKER_ASK_QUANTITY);
    assert_eq!(taker_status, ORDER_STATUS_PARTIALLY_FILLED);

    // The taker's own Order PDA holds the true remaining-on-book quantity
    // (original_quantity - filled_quantity). On-book quantity isn't stored
    // on OrderEntry directly - see state/order_book.rs - so this is the
    // field the program reads both here and at runtime.
    assert_eq!(
        TAKER_BID_QUANTITY - taker_filled,
        TAKER_BID_QUANTITY - MAKER_ASK_QUANTITY
    );
}

#[test]
fn taker_crosses_multiple_resting_orders_best_price_first() {
    // Two resting asks at different prices: 900 and 1000. A taker bid big
    // enough to chew through both must hit 900 first (best price for the
    // taker), then 1000.
    let mut sc = full_setup();
    initialize_market_and_users(&mut sc);

    const BEST_ASK_ID: u64 = 1;
    const BEST_ASK_PRICE: u64 = 900;
    const BEST_ASK_QUANTITY: u64 = 30;

    const SECOND_ASK_ID: u64 = 2;
    const SECOND_ASK_PRICE: u64 = 1000;
    const SECOND_ASK_QUANTITY: u64 = 50;

    // Taker bids at the worse of the two resting prices so both cross.
    const TAKER_BID_ID: u64 = 3;
    const TAKER_BID_PRICE: u64 = 1000;
    const TAKER_BID_QUANTITY: u64 = BEST_ASK_QUANTITY + SECOND_ASK_QUANTITY;

    // Need to post both asks and both rest - seller places two in sequence.
    let ask_one_ix = build_place_order_ix(
        &sc,
        &sc.seller,
        sc.seller_market_user,
        sc.seller_base_ata,
        sc.seller_quote_ata,
        order_book::state::OrderSide::Ask,
        BEST_ASK_ID,
        BEST_ASK_PRICE,
        BEST_ASK_QUANTITY,
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![ask_one_ix],
        &[&sc.seller],
        &sc.seller.pubkey(),
        None,
    )
    .unwrap();
    let ask_two_ix = build_place_order_ix(
        &sc,
        &sc.seller,
        sc.seller_market_user,
        sc.seller_base_ata,
        sc.seller_quote_ata,
        order_book::state::OrderSide::Ask,
        SECOND_ASK_ID,
        SECOND_ASK_PRICE,
        SECOND_ASK_QUANTITY,
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![ask_two_ix],
        &[&sc.seller],
        &sc.seller.pubkey(),
        None,
    )
    .unwrap();

    // Taker walks in book order: best ask (900) then second (1000).
    let taker_ix = build_place_order_with_makers_ix(
        &sc,
        &sc.buyer,
        sc.buyer_market_user,
        sc.buyer_base_ata,
        sc.buyer_quote_ata,
        order_book::state::OrderSide::Bid,
        TAKER_BID_ID,
        TAKER_BID_PRICE,
        TAKER_BID_QUANTITY,
        &[
            (BEST_ASK_ID, sc.seller_market_user),
            (SECOND_ASK_ID, sc.seller_market_user),
        ],
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![taker_ix],
        &[&sc.buyer],
        &sc.buyer.pubkey(),
        None,
    )
    .unwrap();

    // Both resting asks are fully filled.
    let order_one = order_pda(&sc.program_id, &sc.market, BEST_ASK_ID);
    let order_two = order_pda(&sc.program_id, &sc.market, SECOND_ASK_ID);
    assert_eq!(
        read_order_fill_and_status(&sc.svm, &order_one).1,
        ORDER_STATUS_FILLED
    );
    assert_eq!(
        read_order_fill_and_status(&sc.svm, &order_two).1,
        ORDER_STATUS_FILLED
    );

    // Taker got TAKER_BID_QUANTITY lots = TAKER_BID_QUANTITY * BASE_LOT_SIZE raw base tokens.
    let (buyer_base, buyer_quote_rebate) = read_user_unsettled(&sc.svm, &sc.buyer_market_user);
    assert_eq!(buyer_base, TAKER_BID_QUANTITY * BASE_LOT_SIZE);

    // Price-improvement rebate: taker locked at 1000/unit but 30 units
    // filled at 900. Rebate = (1000 - 900) * 30 * quote_lot_size.
    const PRICE_IMPROVEMENT_REBATE: u64 =
        (TAKER_BID_PRICE - BEST_ASK_PRICE) * BEST_ASK_QUANTITY * QUOTE_LOT_SIZE;
    assert_eq!(buyer_quote_rebate, PRICE_IMPROVEMENT_REBATE);

    // Seller's net unsettled_quote = sum of (fill_price * fill_qty * quote_lot_size - fee).
    let gross_one: u64 = BEST_ASK_PRICE * BEST_ASK_QUANTITY * QUOTE_LOT_SIZE;
    let gross_two: u64 = SECOND_ASK_PRICE * SECOND_ASK_QUANTITY * QUOTE_LOT_SIZE;
    let fee_one: u64 = fee_ceil(gross_one);
    let fee_two: u64 = fee_ceil(gross_two);
    let expected_seller_quote = (gross_one - fee_one) + (gross_two - fee_two);
    let (_, seller_quote) = read_user_unsettled(&sc.svm, &sc.seller_market_user);
    assert_eq!(seller_quote, expected_seller_quote);
}

#[test]
fn resting_orders_at_same_price_fill_by_time_priority() {
    // Two resting asks at price 1000: first from seller, then from a second
    // seller. Taker only buys enough to cross the first one. The second
    // must stay on the book untouched.
    let mut sc = full_setup();
    initialize_market_and_users(&mut sc);

    // Bootstrap a third wallet (second seller) with base tokens.
    let second_seller = create_wallet(&mut sc.svm, 10_000_000_000).unwrap();
    let second_seller_base_ata = create_associated_token_account(
        &mut sc.svm,
        &second_seller.pubkey(),
        &sc.base_mint,
        &sc.payer,
        None,
    )
    .unwrap();
    let second_seller_quote_ata = create_associated_token_account(
        &mut sc.svm,
        &second_seller.pubkey(),
        &sc.quote_mint,
        &sc.payer,
        None,
    )
    .unwrap();
    mint_tokens_to_token_account(
        &mut sc.svm,
        &sc.base_mint,
        &second_seller_base_ata,
        TRADER_STARTING_BALANCE,
        &sc.authority,
        None,
    )
    .unwrap();
    let second_seller_market_user =
        market_user_pda(&sc.program_id, &sc.market, &second_seller.pubkey());
    let __ix1 = build_initialize_market_user_ix(&sc, &second_seller.pubkey());
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![__ix1],
        &[&second_seller],
        &second_seller.pubkey(),
        None,
    )
    .unwrap();

    const FIRST_ASK_ID: u64 = 1;
    const SECOND_ASK_ID: u64 = 2;
    const ASK_PRICE_SHARED: u64 = 1000;
    const ASK_QUANTITY_EACH: u64 = 20;

    // Seller 1 first in.
    let __ix2 = build_place_order_ix(
        &sc,
        &sc.seller,
        sc.seller_market_user,
        sc.seller_base_ata,
        sc.seller_quote_ata,
        order_book::state::OrderSide::Ask,
        FIRST_ASK_ID,
        ASK_PRICE_SHARED,
        ASK_QUANTITY_EACH,
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![__ix2],
        &[&sc.seller],
        &sc.seller.pubkey(),
        None,
    )
    .unwrap();
    // Seller 2 second in at the same price.
    let __ix3 = build_place_order_ix(
        &sc,
        &second_seller,
        second_seller_market_user,
        second_seller_base_ata,
        second_seller_quote_ata,
        order_book::state::OrderSide::Ask,
        SECOND_ASK_ID,
        ASK_PRICE_SHARED,
        ASK_QUANTITY_EACH,
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![__ix3],
        &[&second_seller],
        &second_seller.pubkey(),
        None,
    )
    .unwrap();

    // Taker bid buys only enough to cross seller 1's ask.
    const TAKER_BID_ID: u64 = 3;
    let taker_ix = build_place_order_with_makers_ix(
        &sc,
        &sc.buyer,
        sc.buyer_market_user,
        sc.buyer_base_ata,
        sc.buyer_quote_ata,
        order_book::state::OrderSide::Bid,
        TAKER_BID_ID,
        ASK_PRICE_SHARED,
        ASK_QUANTITY_EACH,
        &[(FIRST_ASK_ID, sc.seller_market_user)],
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![taker_ix],
        &[&sc.buyer],
        &sc.buyer.pubkey(),
        None,
    )
    .unwrap();

    // Time priority: seller 1 filled, seller 2 still open.
    let order_one = order_pda(&sc.program_id, &sc.market, FIRST_ASK_ID);
    let order_two = order_pda(&sc.program_id, &sc.market, SECOND_ASK_ID);
    assert_eq!(
        read_order_fill_and_status(&sc.svm, &order_one).1,
        ORDER_STATUS_FILLED
    );
    assert_eq!(
        read_order_fill_and_status(&sc.svm, &order_two).1,
        ORDER_STATUS_OPEN
    );
}

#[test]
fn taker_bid_gets_price_improvement_from_resting_ask() {
    // Taker limit 1000, resting ask at 900. Taker pays 900 (maker's price),
    // gets 100-per-unit price improvement rebated to their unsettled_quote.
    let mut sc = full_setup();
    initialize_market_and_users(&mut sc);

    const MAKER_ASK_ID: u64 = 1;
    const MAKER_ASK_PRICE: u64 = 900;
    const TAKER_BID_PRICE: u64 = 1000;
    const QUANTITY: u64 = 50;

    // Maker ask.
    let __ix4 = build_place_order_ix(
        &sc,
        &sc.seller,
        sc.seller_market_user,
        sc.seller_base_ata,
        sc.seller_quote_ata,
        order_book::state::OrderSide::Ask,
        MAKER_ASK_ID,
        MAKER_ASK_PRICE,
        QUANTITY,
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![__ix4],
        &[&sc.seller],
        &sc.seller.pubkey(),
        None,
    )
    .unwrap();

    // Taker bid - limit 1000.
    const TAKER_BID_ID: u64 = 2;
    let taker_ix = build_place_order_with_makers_ix(
        &sc,
        &sc.buyer,
        sc.buyer_market_user,
        sc.buyer_base_ata,
        sc.buyer_quote_ata,
        order_book::state::OrderSide::Bid,
        TAKER_BID_ID,
        TAKER_BID_PRICE,
        QUANTITY,
        &[(MAKER_ASK_ID, sc.seller_market_user)],
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![taker_ix],
        &[&sc.buyer],
        &sc.buyer.pubkey(),
        None,
    )
    .unwrap();

    // Maker got 900-per-unit (minus fee), not 1000.
    let gross_to_maker: u64 = MAKER_ASK_PRICE * QUANTITY * QUOTE_LOT_SIZE;
    let fee: u64 = fee_ceil(gross_to_maker);
    let expected_net_to_maker: u64 = gross_to_maker - fee;
    let (_, seller_quote) = read_user_unsettled(&sc.svm, &sc.seller_market_user);
    assert_eq!(seller_quote, expected_net_to_maker);

    // Taker locked (TAKER_BID_PRICE * QUANTITY * QUOTE_LOT_SIZE) up front;
    // only (MAKER_ASK_PRICE * QUANTITY * QUOTE_LOT_SIZE) was spent.
    let expected_rebate: u64 = (TAKER_BID_PRICE - MAKER_ASK_PRICE) * QUANTITY * QUOTE_LOT_SIZE;
    let (buyer_base, buyer_quote) = read_user_unsettled(&sc.svm, &sc.buyer_market_user);
    assert_eq!(buyer_base, QUANTITY * BASE_LOT_SIZE);
    assert_eq!(buyer_quote, expected_rebate);
}

#[test]
fn fee_rounds_up_when_gross_is_not_a_bps_multiple() {
    // Rounding regression: with fee_bps = 10, a gross of 501 quote tokens
    // gives 501 * 10 / 10_000 = 0.501, which must round UP to 1 (program-
    // favouring ceiling), not down to 0. A floor here would let makers
    // fill fee-free with many small orders.
    let mut sc = full_setup();
    initialize_market_and_users(&mut sc);

    const MAKER_ASK_ID: u64 = 1;
    const PRICE: u64 = 501;
    const QUANTITY: u64 = 1;
    const GROSS: u64 = PRICE * QUANTITY * QUOTE_LOT_SIZE;
    const EXPECTED_FEE: u64 = fee_ceil(GROSS);
    // Prove this case actually exercises the rounding edge.
    assert!(GROSS * FEE_BASIS_POINTS as u64 % 10_000 != 0);
    assert_eq!(EXPECTED_FEE, GROSS * FEE_BASIS_POINTS as u64 / 10_000 + 1);

    let maker_ix = build_place_order_ix(
        &sc,
        &sc.seller,
        sc.seller_market_user,
        sc.seller_base_ata,
        sc.seller_quote_ata,
        order_book::state::OrderSide::Ask,
        MAKER_ASK_ID,
        PRICE,
        QUANTITY,
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![maker_ix],
        &[&sc.seller],
        &sc.seller.pubkey(),
        None,
    )
    .unwrap();

    const TAKER_BID_ID: u64 = 2;
    let taker_ix = build_place_order_with_makers_ix(
        &sc,
        &sc.buyer,
        sc.buyer_market_user,
        sc.buyer_base_ata,
        sc.buyer_quote_ata,
        order_book::state::OrderSide::Bid,
        TAKER_BID_ID,
        PRICE,
        QUANTITY,
        &[(MAKER_ASK_ID, sc.seller_market_user)],
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![taker_ix],
        &[&sc.buyer],
        &sc.buyer.pubkey(),
        None,
    )
    .unwrap();

    assert_eq!(
        get_token_account_balance(&sc.svm, &sc.fee_vault).unwrap(),
        EXPECTED_FEE
    );
    // Maker's unsettled quote is gross minus the rounded-up fee.
    let (_, seller_quote) = read_user_unsettled(&sc.svm, &sc.seller_market_user);
    assert_eq!(seller_quote, GROSS - EXPECTED_FEE);
}

#[test]
fn fee_vault_receives_exactly_bps_of_taker_gross() {
    // Simpler standalone check of the fee maths: fee_vault must equal
    // ceil((taker gross quote) * fee_bps / 10_000) after a single fill.
    let mut sc = full_setup();
    initialize_market_and_users(&mut sc);

    const MAKER_ASK_ID: u64 = 1;
    const PRICE: u64 = 500;
    const QUANTITY: u64 = 200;
    const GROSS: u64 = PRICE * QUANTITY * QUOTE_LOT_SIZE;
    const EXPECTED_FEE: u64 = fee_ceil(GROSS);

    let __ix5 = build_place_order_ix(
        &sc,
        &sc.seller,
        sc.seller_market_user,
        sc.seller_base_ata,
        sc.seller_quote_ata,
        order_book::state::OrderSide::Ask,
        MAKER_ASK_ID,
        PRICE,
        QUANTITY,
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![__ix5],
        &[&sc.seller],
        &sc.seller.pubkey(),
        None,
    )
    .unwrap();

    const TAKER_BID_ID: u64 = 2;
    let __ix6 = build_place_order_with_makers_ix(
        &sc,
        &sc.buyer,
        sc.buyer_market_user,
        sc.buyer_base_ata,
        sc.buyer_quote_ata,
        order_book::state::OrderSide::Bid,
        TAKER_BID_ID,
        PRICE,
        QUANTITY,
        &[(MAKER_ASK_ID, sc.seller_market_user)],
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![__ix6],
        &[&sc.buyer],
        &sc.buyer.pubkey(),
        None,
    )
    .unwrap();

    assert_eq!(
        get_token_account_balance(&sc.svm, &sc.fee_vault).unwrap(),
        EXPECTED_FEE
    );
}

#[test]
fn authority_can_withdraw_fees_after_match() {
    // Run a fill, confirm fee vault has something, withdraw to authority.
    let mut sc = full_setup();
    initialize_market_and_users(&mut sc);

    // Authority needs a quote ATA to receive the withdrawn fees.
    let authority_quote_ata = create_associated_token_account(
        &mut sc.svm,
        &sc.authority.pubkey(),
        &sc.quote_mint,
        &sc.payer,
        None,
    )
    .unwrap();

    const MAKER_ASK_ID: u64 = 1;
    const PRICE: u64 = 2000;
    const QUANTITY: u64 = 50;
    const GROSS: u64 = PRICE * QUANTITY * QUOTE_LOT_SIZE;
    const EXPECTED_FEE: u64 = fee_ceil(GROSS);

    let __ix7 = build_place_order_ix(
        &sc,
        &sc.seller,
        sc.seller_market_user,
        sc.seller_base_ata,
        sc.seller_quote_ata,
        order_book::state::OrderSide::Ask,
        MAKER_ASK_ID,
        PRICE,
        QUANTITY,
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![__ix7],
        &[&sc.seller],
        &sc.seller.pubkey(),
        None,
    )
    .unwrap();

    const TAKER_BID_ID: u64 = 2;
    let __ix8 = build_place_order_with_makers_ix(
        &sc,
        &sc.buyer,
        sc.buyer_market_user,
        sc.buyer_base_ata,
        sc.buyer_quote_ata,
        order_book::state::OrderSide::Bid,
        TAKER_BID_ID,
        PRICE,
        QUANTITY,
        &[(MAKER_ASK_ID, sc.seller_market_user)],
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![__ix8],
        &[&sc.buyer],
        &sc.buyer.pubkey(),
        None,
    )
    .unwrap();

    assert_eq!(
        get_token_account_balance(&sc.svm, &sc.fee_vault).unwrap(),
        EXPECTED_FEE
    );

    let withdraw_ix = build_withdraw_fees_ix(&sc, &sc.authority.pubkey(), authority_quote_ata);
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![withdraw_ix],
        &[&sc.authority],
        &sc.authority.pubkey(),
        None,
    )
    .unwrap();

    // Fee vault drained, authority received the fees.
    assert_eq!(
        get_token_account_balance(&sc.svm, &sc.fee_vault).unwrap(),
        0
    );
    assert_eq!(
        get_token_account_balance(&sc.svm, &authority_quote_ata).unwrap(),
        EXPECTED_FEE
    );
}

#[test]
fn withdraw_fees_rejects_a_non_authority_signer() {
    // The same fill as `authority_can_withdraw_fees_after_match`, so the fee
    // vault holds something worth taking; then the buyer, not the authority,
    // signs `withdraw_fees` with their own quote ATA as the destination.
    let mut sc = full_setup();
    initialize_market_and_users(&mut sc);

    const MAKER_ASK_ID: u64 = 1;
    const PRICE: u64 = 2000;
    const QUANTITY: u64 = 50;
    const GROSS: u64 = PRICE * QUANTITY * QUOTE_LOT_SIZE;
    const EXPECTED_FEE: u64 = fee_ceil(GROSS);

    let ask_ix = build_place_order_ix(
        &sc,
        &sc.seller,
        sc.seller_market_user,
        sc.seller_base_ata,
        sc.seller_quote_ata,
        order_book::state::OrderSide::Ask,
        MAKER_ASK_ID,
        PRICE,
        QUANTITY,
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![ask_ix],
        &[&sc.seller],
        &sc.seller.pubkey(),
        None,
    )
    .unwrap();

    const TAKER_BID_ID: u64 = 2;
    let bid_ix = build_place_order_with_makers_ix(
        &sc,
        &sc.buyer,
        sc.buyer_market_user,
        sc.buyer_base_ata,
        sc.buyer_quote_ata,
        order_book::state::OrderSide::Bid,
        TAKER_BID_ID,
        PRICE,
        QUANTITY,
        &[(MAKER_ASK_ID, sc.seller_market_user)],
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![bid_ix],
        &[&sc.buyer],
        &sc.buyer.pubkey(),
        None,
    )
    .unwrap();
    assert_eq!(
        get_token_account_balance(&sc.svm, &sc.fee_vault).unwrap(),
        EXPECTED_FEE
    );

    let attack_ix = build_withdraw_fees_ix(&sc, &sc.buyer.pubkey(), sc.buyer_quote_ata);
    let error = failure_text(
        &mut sc.svm,
        vec![attack_ix],
        &[&sc.buyer],
        &sc.buyer.pubkey(),
        "a trader must not be able to withdraw the fee vault",
    );
    assert_fails_with(&error, order_book::errors::ErrorCode::NotMarketAuthority);

    // The fee stays in the vault and the buyer's quote balance is what the
    // fill left: the starting balance less the gross they paid.
    assert_eq!(
        get_token_account_balance(&sc.svm, &sc.fee_vault).unwrap(),
        EXPECTED_FEE
    );
    assert_eq!(
        get_token_account_balance(&sc.svm, &sc.buyer_quote_ata).unwrap(),
        TRADER_STARTING_BALANCE - GROSS
    );
}

#[test]
fn settle_funds_after_match_pays_out_both_unsettled_balances() {
    // End-to-end: match, then call settle_funds for both sides. Both
    // traders must receive the tokens the match credited to their
    // unsettled_* balances.
    let mut sc = full_setup();
    initialize_market_and_users(&mut sc);

    const MAKER_ASK_ID: u64 = 1;
    const PRICE: u64 = 1000;
    const QUANTITY: u64 = 100;
    const GROSS: u64 = PRICE * QUANTITY * QUOTE_LOT_SIZE;
    const EXPECTED_FEE: u64 = fee_ceil(GROSS);
    const EXPECTED_NET_QUOTE_TO_SELLER: u64 = GROSS - EXPECTED_FEE;

    // Maker posts and taker crosses.
    let __ix9 = build_place_order_ix(
        &sc,
        &sc.seller,
        sc.seller_market_user,
        sc.seller_base_ata,
        sc.seller_quote_ata,
        order_book::state::OrderSide::Ask,
        MAKER_ASK_ID,
        PRICE,
        QUANTITY,
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![__ix9],
        &[&sc.seller],
        &sc.seller.pubkey(),
        None,
    )
    .unwrap();
    const TAKER_BID_ID: u64 = 2;
    let __ix10 = build_place_order_with_makers_ix(
        &sc,
        &sc.buyer,
        sc.buyer_market_user,
        sc.buyer_base_ata,
        sc.buyer_quote_ata,
        order_book::state::OrderSide::Bid,
        TAKER_BID_ID,
        PRICE,
        QUANTITY,
        &[(MAKER_ASK_ID, sc.seller_market_user)],
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![__ix10],
        &[&sc.buyer],
        &sc.buyer.pubkey(),
        None,
    )
    .unwrap();

    // Settle both sides.
    let __ix11 = build_settle_funds_ix(
        &sc,
        &sc.buyer.pubkey(),
        sc.buyer_market_user,
        sc.buyer_base_ata,
        sc.buyer_quote_ata,
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![__ix11],
        &[&sc.buyer],
        &sc.buyer.pubkey(),
        None,
    )
    .unwrap();
    let __ix12 = build_settle_funds_ix(
        &sc,
        &sc.seller.pubkey(),
        sc.seller_market_user,
        sc.seller_base_ata,
        sc.seller_quote_ata,
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![__ix12],
        &[&sc.seller],
        &sc.seller.pubkey(),
        None,
    )
    .unwrap();

    // Buyer should now hold `QUANTITY` lots of extra base tokens
    // (QUANTITY * BASE_LOT_SIZE raw minor units) and have paid the gross
    // quote (starting balance minus gross). No price improvement here, so
    // nothing else to refund.
    assert_eq!(
        get_token_account_balance(&sc.svm, &sc.buyer_base_ata).unwrap(),
        QUANTITY * BASE_LOT_SIZE
    );
    assert_eq!(
        get_token_account_balance(&sc.svm, &sc.buyer_quote_ata).unwrap(),
        TRADER_STARTING_BALANCE - GROSS
    );

    // Seller should now hold (starting - QUANTITY lots) base and
    // EXPECTED_NET_QUOTE_TO_SELLER quote.
    assert_eq!(
        get_token_account_balance(&sc.svm, &sc.seller_base_ata).unwrap(),
        TRADER_STARTING_BALANCE - QUANTITY * BASE_LOT_SIZE
    );
    assert_eq!(
        get_token_account_balance(&sc.svm, &sc.seller_quote_ata).unwrap(),
        EXPECTED_NET_QUOTE_TO_SELLER
    );
}

// ---------------------------------------------------------------------------
// Worst-case tree depth
//
// A critbit tree does not rebalance. Asks at prices 2, 4, 8, ..., 2^63 each
// set a new highest price bit, so each one adds an inner node above all the
// cheaper asks and the path to the best ask becomes a chain. The tree key is
// 128 bits with the price in the top 64, so prices alone can stretch a path
// to at most 64 inner nodes, and no path can ever exceed 128. These tests
// build that chain and check that inserting, matching, and canceling at the
// bottom of it still costs little compared with a shallow book.
// ---------------------------------------------------------------------------

// Each extra seller can hold MAX_OPEN_ORDERS_PER_USER resting orders.
const MAX_OPEN_ORDERS_PER_USER: usize = 20;

// Doubling prices 2^1 ..= 2^63. Together with the probe asks at price 1
// placed underneath them, that is every power of two a u64 price can hold.
const CHAIN_PRICE_EXPONENTS: std::ops::RangeInclusive<u32> = 1..=63;

// The probe orders sit at the bottom of the chain, at the lowest price.
const PROBE_PRICE: u64 = 1;

// The most compute a worst-case path may add to any one instruction,
// compared with the same instruction on a book holding only the probes.
const MAX_EXTRA_COMPUTE_UNITS_FROM_DEPTH: u64 = 15_000;

// What the runtime grants an instruction that does not request more.
const DEFAULT_INSTRUCTION_COMPUTE_UNITS: u64 = 200_000;

// Inner nodes between the root and a leaf, as read from the account bytes.
// Offsets come from the program's own types, so a layout change moves them
// with it.
fn best_ask_depth(svm: &LiteSVM, order_book: &Address) -> usize {
    use order_book::state::{slab::NodeTag, OrderBook};

    const DISCRIMINATOR_LEN: usize = 8;
    // OrderTreeNodes: order_tree_type (1) + padding (3) + bump_index (4)
    // + free_list_len (4) + free_list_head (4), then the node array.
    const NODES_OFFSET_IN_TREE: usize = 16;
    // InnerNode: tag (1) + padding (3) + prefix_len (4) + key (16), then
    // children[0], the left (lower-key) child.
    const LEFT_CHILD_OFFSET_IN_NODE: usize = 24;

    let data = svm.get_account(order_book).unwrap().data;
    let asks_root = DISCRIMINATOR_LEN + std::mem::offset_of!(OrderBook, asks_root);
    let asks_nodes =
        DISCRIMINATOR_LEN + std::mem::offset_of!(OrderBook, asks) + NODES_OFFSET_IN_TREE;
    let read_u32 = |offset: usize| u32::from_le_bytes(data[offset..offset + 4].try_into().unwrap());

    let mut handle = read_u32(asks_root) as usize;
    let mut depth = 0;
    loop {
        let node = asks_nodes + handle * order_book::state::slab::NODE_SIZE;
        if data[node] == NodeTag::LeafNode as u8 {
            return depth;
        }
        assert_eq!(data[node], NodeTag::InnerNode as u8);
        // Asks sort lowest key first, so the best ask is always leftmost.
        handle = read_u32(node + LEFT_CHILD_OFFSET_IN_NODE) as usize;
        depth += 1;
    }
}

// Send one instruction and return the compute units it used.
fn send_and_measure(svm: &mut LiteSVM, instruction: Instruction, signer: &Keypair) -> u64 {
    let transaction = build_transaction_from_instructions(
        svm,
        &[instruction],
        &[signer],
        &signer.pubkey(),
        get_transaction_config(MAX_COMPUTE_UNIT_LIMIT),
    )
    .unwrap();
    svm.send_transaction(transaction)
        .unwrap()
        .compute_units_consumed
}

// Creating an order account makes Anchor search for its PDA bump, starting at
// 255 and paying for every seed that lands on the curve. Tests running in
// parallel draw their mints from shared key generation, so the market's
// address, and with it how long that search takes, changes from run to run.
// It has nothing to do with the book's depth, so the comparison takes it out.
// Anchor v2 hashes each candidate with sol_sha256 and checks it against the
// curve, which together cost this many units per rejected bump.
const BUMP_ATTEMPT_UNITS: u64 = 334;

fn order_bump_search_units(program_id: &Address, market: &Address, order_id: u64) -> u64 {
    let (_, bump) = Address::find_program_address(
        &[ORDER_SEED, market.as_ref(), &order_id.to_le_bytes()],
        program_id,
    );
    (u8::MAX - bump) as u64 * BUMP_ATTEMPT_UNITS
}

// A fresh seller with base tokens and a market user account.
fn add_funded_seller(sc: &mut Scenario) -> (Keypair, Address, Address, Address) {
    let seller = create_wallet(&mut sc.svm, 10_000_000_000).unwrap();
    let base_ata = create_associated_token_account(
        &mut sc.svm,
        &seller.pubkey(),
        &sc.base_mint,
        &sc.payer,
        None,
    )
    .unwrap();
    let quote_ata = create_associated_token_account(
        &mut sc.svm,
        &seller.pubkey(),
        &sc.quote_mint,
        &sc.payer,
        None,
    )
    .unwrap();
    mint_tokens_to_token_account(
        &mut sc.svm,
        &sc.base_mint,
        &base_ata,
        TRADER_STARTING_BALANCE,
        &sc.authority,
        None,
    )
    .unwrap();
    let market_user = market_user_pda(&sc.program_id, &sc.market, &seller.pubkey());
    let instruction = build_initialize_market_user_ix(sc, &seller.pubkey());
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![instruction],
        &[&seller],
        &seller.pubkey(),
        None,
    )
    .unwrap();
    (seller, base_ata, quote_ata, market_user)
}

// Insert and fill exclude the order PDA's bump search; see
// order_bump_search_units.
struct ProbeCosts {
    // Inner nodes above the second probe ask once it rests.
    depth: usize,
    insert: u64,
    fill: u64,
    cancel: u64,
}

// Optionally build the doubling-price chain, then run the same three probes
// at the bottom of it: rest an ask at PROBE_PRICE, rest a second one behind
// it, fill the first with a taker bid, and cancel the second.
fn run_probes_at_bottom_of_book(build_chain: bool) -> ProbeCosts {
    use order_book::state::OrderSide;

    let mut sc = full_setup();
    initialize_market_and_users(&mut sc);
    let mut next_order_id: u64 = 1;

    if build_chain {
        let chain_prices: Vec<u64> = CHAIN_PRICE_EXPONENTS
            .map(|exponent| 1u64 << exponent)
            .collect();
        for sellers_orders in chain_prices.chunks(MAX_OPEN_ORDERS_PER_USER) {
            let (seller, base_ata, quote_ata, market_user) = add_funded_seller(&mut sc);
            for &price in sellers_orders {
                let instruction = build_place_order_ix(
                    &sc,
                    &seller,
                    market_user,
                    base_ata,
                    quote_ata,
                    OrderSide::Ask,
                    next_order_id,
                    price,
                    MIN_ORDER_SIZE,
                );
                send_transaction_from_instructions(
                    &mut sc.svm,
                    vec![instruction],
                    &[&seller],
                    &seller.pubkey(),
                    None,
                )
                .unwrap();
                next_order_id += 1;
            }
        }
    }

    let first_probe_id = next_order_id;
    let instruction = build_place_order_ix(
        &sc,
        &sc.seller,
        sc.seller_market_user,
        sc.seller_base_ata,
        sc.seller_quote_ata,
        OrderSide::Ask,
        first_probe_id,
        PROBE_PRICE,
        MIN_ORDER_SIZE,
    );
    let insert = send_and_measure(&mut sc.svm, instruction, &sc.seller)
        - order_bump_search_units(&sc.program_id, &sc.market, first_probe_id);

    let second_probe_id = first_probe_id + 1;
    let instruction = build_place_order_ix(
        &sc,
        &sc.seller,
        sc.seller_market_user,
        sc.seller_base_ata,
        sc.seller_quote_ata,
        OrderSide::Ask,
        second_probe_id,
        PROBE_PRICE,
        MIN_ORDER_SIZE,
    );
    send_and_measure(&mut sc.svm, instruction, &sc.seller);
    let depth = best_ask_depth(&sc.svm, &sc.order_book.pubkey());

    let taker_bid_id = second_probe_id + 1;
    let instruction = build_place_order_with_makers_ix(
        &sc,
        &sc.buyer,
        sc.buyer_market_user,
        sc.buyer_base_ata,
        sc.buyer_quote_ata,
        OrderSide::Bid,
        taker_bid_id,
        PROBE_PRICE,
        MIN_ORDER_SIZE,
        &[(first_probe_id, sc.seller_market_user)],
    );
    let fill = send_and_measure(&mut sc.svm, instruction, &sc.buyer)
        - order_bump_search_units(&sc.program_id, &sc.market, taker_bid_id);
    let first_probe = order_pda(&sc.program_id, &sc.market, first_probe_id);
    assert_eq!(
        read_order_fill_and_status(&sc.svm, &first_probe).1,
        ORDER_STATUS_FILLED
    );

    let instruction = build_cancel_order_ix(
        &sc,
        &sc.seller.pubkey(),
        sc.seller_market_user,
        second_probe_id,
    );
    let cancel = send_and_measure(&mut sc.svm, instruction, &sc.seller);

    ProbeCosts {
        depth,
        insert,
        fill,
        cancel,
    }
}

#[test]
fn doubling_prices_build_the_deepest_path_prices_allow() {
    // 63 chain asks plus two probes at price 1: the chain gives 63 inner
    // nodes above price 1, and the second probe splits from the first on a
    // sequence-number bit, adding one more.
    let deep = run_probes_at_bottom_of_book(true);
    assert_eq!(deep.depth, 64);

    let shallow = run_probes_at_bottom_of_book(false);
    assert_eq!(shallow.depth, 1);
}

#[test]
fn deepest_path_adds_little_compute_to_insert_fill_and_cancel() {
    let deep = run_probes_at_bottom_of_book(true);
    let shallow = run_probes_at_bottom_of_book(false);

    for (operation, deep_units, shallow_units) in [
        ("insert", deep.insert, shallow.insert),
        ("fill", deep.fill, shallow.fill),
        ("cancel", deep.cancel, shallow.cancel),
    ] {
        println!("{operation}: {shallow_units} CU on a shallow book, {deep_units} CU at depth 64");
        assert!(
            deep_units - shallow_units < MAX_EXTRA_COMPUTE_UNITS_FROM_DEPTH,
            "{operation} costs {deep_units} CU at depth 64 against {shallow_units} CU on a shallow book"
        );
        assert!(deep_units < DEFAULT_INSTRUCTION_COMPUTE_UNITS);
    }
}

// ---------------------------------------------------------------------------
// Eviction: a full side makes room for a better order
// ---------------------------------------------------------------------------
//
// A side's 1024 tree nodes hold 512 resting orders, because every order after
// the first adds a leaf and an inner node. These tests fill the bid side with
// 512 one-lot bids, one per price from EVICTION_WORST_BID_PRICE upward, so the
// worst bid is the first one placed: order ID 1, at the lowest price.

const ORDERS_PER_SIDE: u64 = 512;
// One under the 20-order cap, so every filler can still place an order of
// their own (the self-eviction test needs that).
const ORDERS_PER_FILLER: u64 = 19;
const EVICTION_WORST_BID_PRICE: u64 = 100;
const EVICTION_ORDER_QUANTITY: u64 = 1;
const EVICTION_BETTER_BID_PRICE: u64 = 10_000;
const WORST_BID_ORDER_ID: u64 = 1;
const ORDER_STATUS_CANCELLED: u8 = 3;

/// The Token Extensions Program.
fn token_extensions_program_id() -> Address {
    "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb"
        .parse()
        .unwrap()
}

/// Writes a token made with the Token Extensions Program into the test
/// validator and returns its address. With `transfer_fee_basis_points` set,
/// the token has the transfer fee extension charging that fee; with `None` it
/// has no extensions.
///
/// The account is laid out as the token program stores it: the 82-byte base
/// (mint authority, supply, decimals, initialized flag, no freeze authority),
/// padding up to 165 bytes, one account-type byte (1 = mint), then the
/// extension as a 2-byte type (1 = transfer fee config), a 2-byte length (108)
/// and the config: two empty authorities, the withheld amount, and the older
/// and newer fee, each an epoch, a maximum fee and the fee in basis points.
fn add_token_extensions_mint(
    svm: &mut LiteSVM,
    funded_account: &Address,
    mint_authority: &Address,
    decimals: u8,
    transfer_fee_basis_points: Option<u16>,
) -> Address {
    let mut data = Vec::new();
    data.extend_from_slice(&1u32.to_le_bytes());
    data.extend_from_slice(mint_authority.as_ref());
    data.extend_from_slice(&0u64.to_le_bytes());
    data.push(decimals);
    data.push(1);
    data.extend_from_slice(&[0u8; 36]);
    if let Some(basis_points) = transfer_fee_basis_points {
        data.resize(165, 0);
        data.push(1);
        data.extend_from_slice(&1u16.to_le_bytes());
        data.extend_from_slice(&108u16.to_le_bytes());
        data.extend_from_slice(&[0u8; 72]);
        for _ in 0..2 {
            data.extend_from_slice(&0u64.to_le_bytes());
            data.extend_from_slice(&u64::MAX.to_le_bytes());
            data.extend_from_slice(&basis_points.to_le_bytes());
        }
    }
    let mint = Keypair::new().pubkey();
    write_token_extensions_account(svm, funded_account, mint, data);
    mint
}

/// Stores `data` at `address` as an account the Token Extensions Program
/// owns. `funded_account` is any existing wallet: its account is copied so
/// the new one starts with enough SOL to be rent exempt.
fn write_token_extensions_account(
    svm: &mut LiteSVM,
    funded_account: &Address,
    address: Address,
    data: Vec<u8>,
) {
    let mut account = svm
        .get_account(funded_account)
        .expect("funded account exists");
    account.data = data;
    account.owner = token_extensions_program_id();
    account.executable = false;
    svm.set_account(address, account).unwrap();
}

/// Tries to open a market for two Token Extensions tokens, the base token
/// charging `transfer_fee_basis_points` on every transfer when that is set.
/// Returns the scenario and the result of the transaction, which creates the
/// order book account and then calls `initialize_market` with the Token
/// Extensions Program as its token program.
fn open_market_with_token_extensions_tokens(
    transfer_fee_basis_points: Option<u16>,
) -> (Scenario, Result<(), String>) {
    let mut sc = full_setup();
    let payer = sc.payer.pubkey();
    let authority = sc.authority.pubkey();

    sc.base_mint = add_token_extensions_mint(
        &mut sc.svm,
        &payer,
        &authority,
        BASE_DECIMALS,
        transfer_fee_basis_points,
    );
    sc.quote_mint =
        add_token_extensions_mint(&mut sc.svm, &payer, &authority, QUOTE_DECIMALS, None);
    sc.market = market_pda(
        &sc.program_id,
        &sc.base_mint,
        &sc.quote_mint,
        &authority,
        MARKET_ID,
    );
    sc.base_vault = vault_pda(&sc.program_id, BASE_VAULT_SEED, &sc.market);
    sc.quote_vault = vault_pda(&sc.program_id, QUOTE_VAULT_SEED, &sc.market);
    sc.fee_vault = vault_pda(&sc.program_id, FEE_VAULT_SEED, &sc.market);

    // Same instruction as every other test, with the Token Extensions Program
    // in place of the Classic Token Program.
    let create_order_book_instruction = build_create_order_book_account_ix(&sc, &authority);
    let mut initialize_market_instruction = build_initialize_market_ix(
        &sc,
        FEE_BASIS_POINTS,
        TICK_SIZE,
        BASE_LOT_SIZE,
        QUOTE_LOT_SIZE,
        MIN_ORDER_SIZE,
    );
    for account in initialize_market_instruction.accounts.iter_mut() {
        if account.pubkey == token_program_id() {
            account.pubkey = token_extensions_program_id();
        }
    }
    let result = send_transaction_from_instructions(
        &mut sc.svm,
        vec![create_order_book_instruction, initialize_market_instruction],
        &[&sc.authority, &sc.order_book],
        &authority,
        None,
    )
    .map(|_| ())
    .map_err(|error| format!("{error:?}"));
    (sc, result)
}

/// A token with the transfer fee extension keeps part of every transfer, so a
/// vault would receive less than the market records. With a 1% fee on the
/// base token, an ask that locks 1,000,000 minor units would put 990,000 in
/// the base vault while the order rests for 1,000,000. Cancelling it would
/// credit the seller 1,000,000, and `settle_funds` would then pay the missing
/// 10,000 out of other sellers' tokens, or fail once the vault runs short.
/// The market refuses the token when it is opened.
#[test]
fn test_initialize_market_refuses_a_token_with_a_transfer_fee() {
    let (sc, result) = open_market_with_token_extensions_tokens(Some(100));
    let error = result.expect_err("a market opened for a token with a transfer fee");
    assert_fails_with(
        &error,
        order_book::errors::ErrorCode::TransferFeeNotSupported,
    );
    assert!(
        sc.svm.get_account(&sc.market).is_none(),
        "the market was created"
    );
    assert!(
        sc.svm.get_account(&sc.base_vault).is_none(),
        "the base vault was created"
    );
}

/// A Token Extensions token without the transfer fee extension is accepted:
/// the market and its three vaults are created.
#[test]
fn test_initialize_market_accepts_a_token_extensions_token_without_a_transfer_fee() {
    let (sc, result) = open_market_with_token_extensions_tokens(None);
    result.expect("a market opens for Token Extensions tokens with no transfer fee");
    let market_account = sc.svm.get_account(&sc.market).expect("market exists");
    assert_eq!(market_account.owner, sc.program_id);
    for vault in [sc.base_vault, sc.quote_vault, sc.fee_vault] {
        let vault_account = sc.svm.get_account(&vault).expect("vault exists");
        assert_eq!(vault_account.owner, token_extensions_program_id());
    }
}

/// The runtime reports a program error as `Custom(n)`, and `#[error_code]`
/// numbers the variants from 6000, so this is the text a failed transaction
/// carries for `code`.
fn custom_error(code: order_book::errors::ErrorCode) -> String {
    format!("Custom({})", code as u32 + 6000)
}

/// Sends instructions that must fail and returns the failure text, so the
/// caller can assert on the error code with `assert_fails_with`. Panics with
/// `must_fail` if the transaction goes through.
fn failure_text(
    svm: &mut LiteSVM,
    instructions: Vec<Instruction>,
    signers: &[&Keypair],
    payer: &Address,
    must_fail: &str,
) -> String {
    match send_transaction_from_instructions(svm, instructions, signers, payer, None) {
        Ok(_) => panic!("{must_fail}"),
        Err(error) => format!("{error:?}"),
    }
}

/// Asserts that a failure text carries `code`: the one error the call under
/// test must refuse with, not merely some error.
fn assert_fails_with(error: &str, code: order_book::errors::ErrorCode) {
    let expected = custom_error(code);
    assert!(
        error.contains(&expected),
        "expected the failure to carry {expected}, got: {error}"
    );
}

/// Asserts that a failure text is the System Program refusing to create
/// `address` because an account already exists there: its `AccountAlreadyInUse`
/// error, number 0, from the second instruction of the transaction, with a
/// log line that names the address.
fn assert_account_already_in_use(error: &str, address: &Address) {
    assert!(
        error.contains("InstructionError(1, Custom(0))"),
        "expected the System Program's AccountAlreadyInUse error, got: {error}"
    );
    let named_in_log = error
        .split("\", \"")
        .any(|log| log.contains(&address.to_string()) && log.contains("already in use"));
    assert!(
        named_in_log,
        "expected a log saying {address} is already in use, got: {error}"
    );
}

struct Trader {
    keypair: Keypair,
    market_user: Address,
    base_ata: Address,
    quote_ata: Address,
}

fn create_trader(sc: &mut Scenario) -> Trader {
    let keypair = create_wallet(&mut sc.svm, 10_000_000_000).unwrap();
    let base_ata = create_associated_token_account(
        &mut sc.svm,
        &keypair.pubkey(),
        &sc.base_mint,
        &sc.payer,
        None,
    )
    .unwrap();
    let quote_ata = create_associated_token_account(
        &mut sc.svm,
        &keypair.pubkey(),
        &sc.quote_mint,
        &sc.payer,
        None,
    )
    .unwrap();
    mint_tokens_to_token_account(
        &mut sc.svm,
        &sc.quote_mint,
        &quote_ata,
        TRADER_STARTING_BALANCE,
        &sc.authority,
        None,
    )
    .unwrap();
    let init_ix = build_initialize_market_user_ix(sc, &keypair.pubkey());
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![init_ix],
        &[&keypair],
        &keypair.pubkey(),
        None,
    )
    .unwrap();
    let market_user = market_user_pda(&sc.program_id, &sc.market, &keypair.pubkey());
    Trader {
        keypair,
        market_user,
        base_ata,
        quote_ata,
    }
}

/// Fill the bid side to capacity. Returns the fillers in order; the first one
/// owns the worst bid, `WORST_BID_ORDER_ID`.
fn fill_bid_side(sc: &mut Scenario) -> Vec<Trader> {
    let mut fillers: Vec<Trader> = vec![];
    for order_id in 1..=ORDERS_PER_SIDE {
        if (order_id - 1) % ORDERS_PER_FILLER == 0 {
            fillers.push(create_trader(sc));
        }
        let filler = fillers.last().unwrap();
        let price = EVICTION_WORST_BID_PRICE + (order_id - 1);
        let ix = build_place_order_ix(
            sc,
            &filler.keypair,
            filler.market_user,
            filler.base_ata,
            filler.quote_ata,
            order_book::state::OrderSide::Bid,
            order_id,
            price,
            EVICTION_ORDER_QUANTITY,
        );
        send_transaction_from_instructions(
            &mut sc.svm,
            vec![ix],
            &[&filler.keypair],
            &filler.keypair.pubkey(),
            None,
        )
        .unwrap_or_else(|error| panic!("bid {order_id} should rest: {error:?}"));
    }
    fillers
}

#[allow(clippy::too_many_arguments)]
fn place_bid(
    sc: &mut Scenario,
    trader: &Trader,
    order_id: u64,
    price: u64,
    evicted_pairs: &[(u64, Address)],
) -> Result<(), String> {
    let ix = build_place_order_with_makers_ix(
        sc,
        &trader.keypair,
        trader.market_user,
        trader.base_ata,
        trader.quote_ata,
        order_book::state::OrderSide::Bid,
        order_id,
        price,
        EVICTION_ORDER_QUANTITY,
        evicted_pairs,
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![ix],
        &[&trader.keypair],
        &trader.keypair.pubkey(),
        None,
    )
    .map_err(|error| format!("{error:?}"))
}

fn read_open_order_count(svm: &LiteSVM, market_user: &Address) -> u32 {
    // After the two unsettled balances comes the Borsh Vec length prefix.
    let offset = USER_ACCOUNT_UNSETTLED_QUOTE_OFFSET + 8;
    let data = svm.get_account(market_user).unwrap().data;
    u32::from_le_bytes(data[offset..offset + 4].try_into().unwrap())
}

#[test]
fn full_side_refuses_an_order_no_better_than_its_worst() {
    let mut sc = full_setup();
    initialize_market_and_users(&mut sc);
    let fillers = fill_bid_side(&mut sc);
    let next_order_id = ORDERS_PER_SIDE + 1;

    // Worse than the worst bid, and equal to it: equal is not better,
    // because the resting bid got there first.
    for price in [EVICTION_WORST_BID_PRICE - 1, EVICTION_WORST_BID_PRICE] {
        let error = place_bid(
            &mut sc,
            &fillers[1],
            next_order_id,
            price,
            &[(WORST_BID_ORDER_ID, fillers[0].market_user)],
        )
        .expect_err("a bid no better than the worst must not evict it");
        assert!(
            error.contains(&custom_error(order_book::errors::ErrorCode::OrderBookFull)),
            "{error}"
        );
    }

    let (_, status) = read_order_fill_and_status(
        &sc.svm,
        &order_pda(&sc.program_id, &sc.market, WORST_BID_ORDER_ID),
    );
    assert_eq!(status, ORDER_STATUS_OPEN);
}

#[test]
fn better_order_evicts_the_worst_and_rests() {
    let mut sc = full_setup();
    initialize_market_and_users(&mut sc);
    let fillers = fill_bid_side(&mut sc);
    let newcomer = create_trader(&mut sc);
    let new_order_id = ORDERS_PER_SIDE + 1;

    place_bid(
        &mut sc,
        &newcomer,
        new_order_id,
        EVICTION_BETTER_BID_PRICE,
        &[(WORST_BID_ORDER_ID, fillers[0].market_user)],
    )
    .unwrap();

    let evicted_order = order_pda(&sc.program_id, &sc.market, WORST_BID_ORDER_ID);
    let (_, evicted_status) = read_order_fill_and_status(&sc.svm, &evicted_order);
    assert_eq!(evicted_status, ORDER_STATUS_CANCELLED);

    // The evicted bid's whole lock is owed back to its owner, exactly as a
    // cancel would owe it.
    let (_, evicted_unsettled_quote) = read_user_unsettled(&sc.svm, &fillers[0].market_user);
    assert_eq!(
        evicted_unsettled_quote,
        EVICTION_WORST_BID_PRICE * EVICTION_ORDER_QUANTITY * QUOTE_LOT_SIZE
    );
    assert_eq!(
        read_open_order_count(&sc.svm, &fillers[0].market_user),
        (ORDERS_PER_FILLER - 1) as u32
    );

    let (_, new_status) = read_order_fill_and_status(
        &sc.svm,
        &order_pda(&sc.program_id, &sc.market, new_order_id),
    );
    assert_eq!(new_status, ORDER_STATUS_OPEN);
    assert_eq!(read_open_order_count(&sc.svm, &newcomer.market_user), 1);

    // The side is still full, and its worst bid is now order 2, one tick up.
    let error = place_bid(
        &mut sc,
        &newcomer,
        new_order_id + 1,
        EVICTION_WORST_BID_PRICE + 1,
        &[(WORST_BID_ORDER_ID + 1, fillers[0].market_user)],
    )
    .expect_err("the side is still full after an eviction");
    assert!(
        error.contains(&custom_error(order_book::errors::ErrorCode::OrderBookFull)),
        "{error}"
    );
}

#[test]
fn evicted_maker_settles_their_refund() {
    let mut sc = full_setup();
    initialize_market_and_users(&mut sc);
    let fillers = fill_bid_side(&mut sc);
    let newcomer = create_trader(&mut sc);

    let evicted = &fillers[0];
    let quote_before = get_token_account_balance(&sc.svm, &evicted.quote_ata).unwrap();

    place_bid(
        &mut sc,
        &newcomer,
        ORDERS_PER_SIDE + 1,
        EVICTION_BETTER_BID_PRICE,
        &[(WORST_BID_ORDER_ID, evicted.market_user)],
    )
    .unwrap();

    let settle_ix = build_settle_funds_ix(
        &sc,
        &evicted.keypair.pubkey(),
        evicted.market_user,
        evicted.base_ata,
        evicted.quote_ata,
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![settle_ix],
        &[&evicted.keypair],
        &evicted.keypair.pubkey(),
        None,
    )
    .unwrap();

    let quote_after = get_token_account_balance(&sc.svm, &evicted.quote_ata).unwrap();
    assert_eq!(
        quote_after - quote_before,
        EVICTION_WORST_BID_PRICE * EVICTION_ORDER_QUANTITY * QUOTE_LOT_SIZE
    );
    assert_eq!(read_user_unsettled(&sc.svm, &evicted.market_user), (0, 0));
}

#[test]
fn eviction_rejects_missing_or_wrong_evicted_accounts() {
    let mut sc = full_setup();
    initialize_market_and_users(&mut sc);
    let fillers = fill_bid_side(&mut sc);
    let newcomer = create_trader(&mut sc);
    let new_order_id = ORDERS_PER_SIDE + 1;

    let error = place_bid(
        &mut sc,
        &newcomer,
        new_order_id,
        EVICTION_BETTER_BID_PRICE,
        &[],
    )
    .expect_err("a full side needs the evicted order named");
    assert!(
        error.contains(&custom_error(
            order_book::errors::ErrorCode::MissingEvictedAccounts
        )),
        "{error}"
    );

    // Order 2 is resting, but it is not the worst bid.
    let error = place_bid(
        &mut sc,
        &newcomer,
        new_order_id,
        EVICTION_BETTER_BID_PRICE,
        &[(WORST_BID_ORDER_ID + 1, fillers[0].market_user)],
    )
    .expect_err("only the worst order may be evicted");
    assert!(
        error.contains(&custom_error(
            order_book::errors::ErrorCode::EvictedAccountMismatch
        )),
        "{error}"
    );

    // The right order, with someone else's MarketUser to credit.
    let error = place_bid(
        &mut sc,
        &newcomer,
        new_order_id,
        EVICTION_BETTER_BID_PRICE,
        &[(WORST_BID_ORDER_ID, fillers[1].market_user)],
    )
    .expect_err("the refund must go to the evicted order's owner");
    assert!(
        error.contains(&custom_error(
            order_book::errors::ErrorCode::EvictedAccountMismatch
        )),
        "{error}"
    );

    let (_, status) = read_order_fill_and_status(
        &sc.svm,
        &order_pda(&sc.program_id, &sc.market, WORST_BID_ORDER_ID),
    );
    assert_eq!(status, ORDER_STATUS_OPEN);
}

#[test]
fn trader_can_evict_their_own_worst_order() {
    let mut sc = full_setup();
    initialize_market_and_users(&mut sc);
    let fillers = fill_bid_side(&mut sc);
    let owner = &fillers[0];
    let new_order_id = ORDERS_PER_SIDE + 1;

    // Only the evicted order is passed: the owner's MarketUser is already the
    // instruction's `market_user`, and Anchor refuses it a second time.
    let mut ix = build_place_order_ix(
        &sc,
        &owner.keypair,
        owner.market_user,
        owner.base_ata,
        owner.quote_ata,
        order_book::state::OrderSide::Bid,
        new_order_id,
        EVICTION_BETTER_BID_PRICE,
        EVICTION_ORDER_QUANTITY,
    );
    ix.accounts.push(AccountMeta::new(
        order_pda(&sc.program_id, &sc.market, WORST_BID_ORDER_ID),
        false,
    ));
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![ix],
        &[&owner.keypair],
        &owner.keypair.pubkey(),
        None,
    )
    .unwrap();

    let (_, evicted_status) = read_order_fill_and_status(
        &sc.svm,
        &order_pda(&sc.program_id, &sc.market, WORST_BID_ORDER_ID),
    );
    assert_eq!(evicted_status, ORDER_STATUS_CANCELLED);
    let (_, unsettled_quote) = read_user_unsettled(&sc.svm, &owner.market_user);
    assert_eq!(
        unsettled_quote,
        EVICTION_WORST_BID_PRICE * EVICTION_ORDER_QUANTITY * QUOTE_LOT_SIZE
    );
    // One order out, one order in.
    assert_eq!(
        read_open_order_count(&sc.svm, &owner.market_user),
        ORDERS_PER_FILLER as u32
    );
}

#[test]
fn full_side_cancel_of_the_last_scanned_order_fits_the_default_budget() {
    // `cancel_order` finds the order's tree key by walking the side from the
    // best price down, so on a full bid side the worst bid is the last of
    // 512 leaves it reads. That is the most compute a cancel can cost.
    let mut sc = full_setup();
    initialize_market_and_users(&mut sc);
    let fillers = fill_bid_side(&mut sc);

    let instruction = build_cancel_order_ix(
        &sc,
        &fillers[0].keypair.pubkey(),
        fillers[0].market_user,
        WORST_BID_ORDER_ID,
    );
    let units = send_and_measure(&mut sc.svm, instruction, &fillers[0].keypair);
    println!("cancel of the last of {ORDERS_PER_SIDE} bids scanned: {units} CU");
    assert!(units < DEFAULT_INSTRUCTION_COMPUTE_UNITS, "{units} CU");

    let (_, status) = read_order_fill_and_status(
        &sc.svm,
        &order_pda(&sc.program_id, &sc.market, WORST_BID_ORDER_ID),
    );
    assert_eq!(status, ORDER_STATUS_CANCELLED);
}

// ---------------------------------------------------------------------------
// Pause and resume: a pause stops new orders and nothing else.
// ---------------------------------------------------------------------------

// The pause tests share one resting ask and one crossing bid. Chosen apart
// from the suite's other sizes so a balance that matches is this test's own.
const PAUSE_ASK_ID: u64 = 1;
const PAUSE_BID_ID: u64 = 2;
const PAUSE_PRICE: u64 = 1_300;
const PAUSE_QUANTITY: u64 = 7;
const PAUSE_GROSS: u64 = PAUSE_PRICE * PAUSE_QUANTITY * QUOTE_LOT_SIZE;
const PAUSE_LOCKED_BASE: u64 = PAUSE_QUANTITY * BASE_LOT_SIZE;

/// Sign `pause_market` or `resume_market` as `signer`.
fn send_market_switch(
    svm: &mut LiteSVM,
    instruction: Instruction,
    signer: &Keypair,
) -> Result<(), String> {
    send_transaction_from_instructions(svm, vec![instruction], &[signer], &signer.pubkey(), None)
        .map_err(|error| format!("{error:?}"))
}

/// The seller places the pause tests' ask. Returns the program's error text
/// when the market refuses it.
fn place_pause_ask(sc: &mut Scenario) -> Result<(), String> {
    let ix = build_place_order_ix(
        sc,
        &sc.seller,
        sc.seller_market_user,
        sc.seller_base_ata,
        sc.seller_quote_ata,
        order_book::state::OrderSide::Ask,
        PAUSE_ASK_ID,
        PAUSE_PRICE,
        PAUSE_QUANTITY,
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![ix],
        &[&sc.seller],
        &sc.seller.pubkey(),
        None,
    )
    .map_err(|error| format!("{error:?}"))
}

#[test]
fn pause_market_refuses_new_orders_with_market_paused() {
    let mut sc = full_setup();
    initialize_market_and_users(&mut sc);

    let pause_ix = build_pause_market_ix(&sc, &sc.authority.pubkey());
    send_market_switch(&mut sc.svm, pause_ix, &sc.authority).unwrap();

    let error = place_pause_ask(&mut sc).expect_err("a paused market must not take an order");
    assert!(
        error.contains(&custom_error(order_book::errors::ErrorCode::MarketPaused)),
        "{error}"
    );
    // The refused ask locked nothing.
    assert_eq!(
        get_token_account_balance(&sc.svm, &sc.base_vault).unwrap(),
        0
    );
    assert_eq!(
        get_token_account_balance(&sc.svm, &sc.seller_base_ata).unwrap(),
        TRADER_STARTING_BALANCE
    );
}

#[test]
fn paused_market_still_cancels_and_settles_a_resting_order() {
    let mut sc = full_setup();
    initialize_market_and_users(&mut sc);

    place_pause_ask(&mut sc).unwrap();
    assert_eq!(
        get_token_account_balance(&sc.svm, &sc.base_vault).unwrap(),
        PAUSE_LOCKED_BASE
    );

    let pause_ix = build_pause_market_ix(&sc, &sc.authority.pubkey());
    send_market_switch(&mut sc.svm, pause_ix, &sc.authority).unwrap();

    // The ask was placed before the pause; its owner can still cancel it
    // and take the locked NVDAx back out while the market is paused.
    let cancel_ix = build_cancel_order_ix(
        &sc,
        &sc.seller.pubkey(),
        sc.seller_market_user,
        PAUSE_ASK_ID,
    );
    let settle_ix = build_settle_funds_ix(
        &sc,
        &sc.seller.pubkey(),
        sc.seller_market_user,
        sc.seller_base_ata,
        sc.seller_quote_ata,
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![cancel_ix, settle_ix],
        &[&sc.seller],
        &sc.seller.pubkey(),
        None,
    )
    .unwrap();

    let (_, status) = read_order_fill_and_status(
        &sc.svm,
        &order_pda(&sc.program_id, &sc.market, PAUSE_ASK_ID),
    );
    assert_eq!(status, ORDER_STATUS_CANCELLED);
    assert_eq!(
        get_token_account_balance(&sc.svm, &sc.base_vault).unwrap(),
        0
    );
    assert_eq!(
        get_token_account_balance(&sc.svm, &sc.seller_base_ata).unwrap(),
        TRADER_STARTING_BALANCE
    );
}

#[test]
fn paused_market_still_pays_out_fills_and_withdraws_fees() {
    let mut sc = full_setup();
    initialize_market_and_users(&mut sc);

    let authority_quote_ata = create_associated_token_account(
        &mut sc.svm,
        &sc.authority.pubkey(),
        &sc.quote_mint,
        &sc.payer,
        None,
    )
    .unwrap();

    // A fill before the pause leaves the seller owed quote in their
    // unsettled balance and the fee vault holding the taker fee.
    place_pause_ask(&mut sc).unwrap();
    let bid_ix = build_place_order_with_makers_ix(
        &sc,
        &sc.buyer,
        sc.buyer_market_user,
        sc.buyer_base_ata,
        sc.buyer_quote_ata,
        order_book::state::OrderSide::Bid,
        PAUSE_BID_ID,
        PAUSE_PRICE,
        PAUSE_QUANTITY,
        &[(PAUSE_ASK_ID, sc.seller_market_user)],
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![bid_ix],
        &[&sc.buyer],
        &sc.buyer.pubkey(),
        None,
    )
    .unwrap();
    let expected_fee = fee_ceil(PAUSE_GROSS);
    assert_eq!(
        get_token_account_balance(&sc.svm, &sc.fee_vault).unwrap(),
        expected_fee
    );

    let pause_ix = build_pause_market_ix(&sc, &sc.authority.pubkey());
    send_market_switch(&mut sc.svm, pause_ix, &sc.authority).unwrap();

    // The maker's settlement goes through while paused.
    let settle_ix = build_settle_funds_ix(
        &sc,
        &sc.seller.pubkey(),
        sc.seller_market_user,
        sc.seller_base_ata,
        sc.seller_quote_ata,
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![settle_ix],
        &[&sc.seller],
        &sc.seller.pubkey(),
        None,
    )
    .unwrap();
    assert_eq!(
        get_token_account_balance(&sc.svm, &sc.seller_quote_ata).unwrap(),
        PAUSE_GROSS - expected_fee
    );

    // So does the authority's fee withdrawal.
    let withdraw_ix = build_withdraw_fees_ix(&sc, &sc.authority.pubkey(), authority_quote_ata);
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![withdraw_ix],
        &[&sc.authority],
        &sc.authority.pubkey(),
        None,
    )
    .unwrap();
    assert_eq!(
        get_token_account_balance(&sc.svm, &sc.fee_vault).unwrap(),
        0
    );
    assert_eq!(
        get_token_account_balance(&sc.svm, &authority_quote_ata).unwrap(),
        expected_fee
    );
}

#[test]
fn resume_market_accepts_orders_again() {
    let mut sc = full_setup();
    initialize_market_and_users(&mut sc);

    let pause_ix = build_pause_market_ix(&sc, &sc.authority.pubkey());
    send_market_switch(&mut sc.svm, pause_ix, &sc.authority).unwrap();
    let error = place_pause_ask(&mut sc).expect_err("a paused market must not take an order");
    assert!(
        error.contains(&custom_error(order_book::errors::ErrorCode::MarketPaused)),
        "{error}"
    );

    let resume_ix = build_resume_market_ix(&sc, &sc.authority.pubkey());
    send_market_switch(&mut sc.svm, resume_ix, &sc.authority).unwrap();

    // The same ask, refused a moment ago, now rests and locks its base. Its
    // bytes are identical to the refused transaction's, so it needs a fresh
    // blockhash to be taken as a new transaction.
    sc.svm.expire_blockhash();
    place_pause_ask(&mut sc).unwrap();
    assert_eq!(
        get_token_account_balance(&sc.svm, &sc.base_vault).unwrap(),
        PAUSE_LOCKED_BASE
    );
}

#[test]
fn only_the_market_authority_can_pause_or_resume() {
    let mut sc = full_setup();
    initialize_market_and_users(&mut sc);

    // A trader signing `pause_market` is refused, and the market stays open:
    // the ask goes through afterwards.
    let pause_ix = build_pause_market_ix(&sc, &sc.buyer.pubkey());
    let error = send_market_switch(&mut sc.svm, pause_ix, &sc.buyer)
        .expect_err("only the market authority may pause");
    assert!(
        error.contains(&custom_error(
            order_book::errors::ErrorCode::NotMarketAuthority
        )),
        "{error}"
    );
    place_pause_ask(&mut sc).unwrap();

    // Once the authority has paused, a trader signing `resume_market` is
    // refused too, and the market stays paused: the buyer's bid is refused.
    let pause_ix = build_pause_market_ix(&sc, &sc.authority.pubkey());
    send_market_switch(&mut sc.svm, pause_ix, &sc.authority).unwrap();
    let resume_ix = build_resume_market_ix(&sc, &sc.buyer.pubkey());
    let error = send_market_switch(&mut sc.svm, resume_ix, &sc.buyer)
        .expect_err("only the market authority may resume");
    assert!(
        error.contains(&custom_error(
            order_book::errors::ErrorCode::NotMarketAuthority
        )),
        "{error}"
    );
    let bid_ix = build_place_order_ix(
        &sc,
        &sc.buyer,
        sc.buyer_market_user,
        sc.buyer_base_ata,
        sc.buyer_quote_ata,
        order_book::state::OrderSide::Bid,
        PAUSE_BID_ID,
        PAUSE_PRICE,
        PAUSE_QUANTITY,
    );
    let error = send_transaction_from_instructions(
        &mut sc.svm,
        vec![bid_ix],
        &[&sc.buyer],
        &sc.buyer.pubkey(),
        None,
    )
    .map_err(|error| format!("{error:?}"))
    .expect_err("a paused market must not take an order");
    assert!(
        error.contains(&custom_error(order_book::errors::ErrorCode::MarketPaused)),
        "{error}"
    );
}

// ---------------------------------------------------------------------------
// Closing accounts: a finished order and an idle MarketUser give their rent
// back to the owner who paid it. Every test here uses the seller's ask of
// CLOSE_QUANTITY lots at CLOSE_PRICE (order CLOSE_ASK_ID), and the ones that
// need a fill cross it with the buyer's bid (order CLOSE_BID_ID).
// ---------------------------------------------------------------------------

const CLOSE_PRICE: u64 = 100;
const CLOSE_QUANTITY: u64 = 5;
const CLOSE_ASK_ID: u64 = 1;
const CLOSE_BID_ID: u64 = 2;

// A closed account has no lamports and no data. Anchor's `close` constraint
// moves the rent out and hands the account back to the system program.
fn account_is_open(svm: &LiteSVM, address: &Address) -> bool {
    svm.get_account(address)
        .is_some_and(|account| account.lamports > 0 && !account.data.is_empty())
}

// The lamports an open account holds, which closing it returns to whoever
// paid its rent.
fn rent_of(svm: &LiteSVM, address: &Address) -> u64 {
    svm.get_account(address).unwrap().lamports
}

// What one transaction with a single signer costs its fee payer, measured by
// sending `wallet` a zero-lamport transfer to itself: nothing else in that
// transaction moves lamports. A fresh blockhash first, so repeated
// measurements are distinct transactions.
fn transaction_fee(svm: &mut LiteSVM, wallet: &Keypair) -> u64 {
    let address = wallet.pubkey();
    svm.expire_blockhash();
    let before = get_sol_balance(svm, &address);
    send_transaction_from_instructions(
        svm,
        vec![system_instruction::transfer(&address, &address, 0)],
        &[wallet],
        &address,
        None,
    )
    .unwrap();
    before - get_sol_balance(svm, &address)
}

/// The seller rests the closing tests' ask.
fn place_close_ask(sc: &mut Scenario) {
    let ask_ix = build_place_order_ix(
        sc,
        &sc.seller,
        sc.seller_market_user,
        sc.seller_base_ata,
        sc.seller_quote_ata,
        order_book::state::OrderSide::Ask,
        CLOSE_ASK_ID,
        CLOSE_PRICE,
        CLOSE_QUANTITY,
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![ask_ix],
        &[&sc.seller],
        &sc.seller.pubkey(),
        None,
    )
    .unwrap();
}

/// The buyer crosses the seller's ask with a bid of `quantity` lots at the
/// same price: the whole ask when `quantity` is CLOSE_QUANTITY, part of it
/// otherwise.
fn cross_close_ask(sc: &mut Scenario, quantity: u64) {
    let bid_ix = build_place_order_with_makers_ix(
        sc,
        &sc.buyer,
        sc.buyer_market_user,
        sc.buyer_base_ata,
        sc.buyer_quote_ata,
        order_book::state::OrderSide::Bid,
        CLOSE_BID_ID,
        CLOSE_PRICE,
        quantity,
        &[(CLOSE_ASK_ID, sc.seller_market_user)],
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![bid_ix],
        &[&sc.buyer],
        &sc.buyer.pubkey(),
        None,
    )
    .unwrap();
}

/// The seller cancels their ask, which credits its locked base to their
/// unsettled balance.
fn cancel_close_ask(sc: &mut Scenario) {
    let cancel_ix =
        build_cancel_order_ix(sc, &sc.seller.pubkey(), sc.seller_market_user, CLOSE_ASK_ID);
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![cancel_ix],
        &[&sc.seller],
        &sc.seller.pubkey(),
        None,
    )
    .unwrap();
}

/// The seller settles, emptying their unsettled balances.
fn settle_seller(sc: &mut Scenario) {
    let settle_ix = build_settle_funds_ix(
        sc,
        &sc.seller.pubkey(),
        sc.seller_market_user,
        sc.seller_base_ata,
        sc.seller_quote_ata,
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![settle_ix],
        &[&sc.seller],
        &sc.seller.pubkey(),
        None,
    )
    .unwrap();
}

/// Sends `close_ix`, which closes `account`, signed and paid by `owner`.
/// Asserts the account is gone afterwards and that the owner's balance rose
/// by exactly the account's rent, less the transaction fee.
fn assert_close_returns_rent(
    svm: &mut LiteSVM,
    close_ix: Instruction,
    account: &Address,
    owner: &Keypair,
) {
    let rent = rent_of(svm, account);
    let fee = transaction_fee(svm, owner);
    let before = get_sol_balance(svm, &owner.pubkey());

    send_transaction_from_instructions(svm, vec![close_ix], &[owner], &owner.pubkey(), None)
        .unwrap();

    assert!(!account_is_open(svm, account));
    assert_eq!(get_sol_balance(svm, &owner.pubkey()), before + rent - fee);
}

#[test]
fn close_order_returns_a_cancelled_orders_rent() {
    let mut sc = full_setup();
    initialize_market_and_users(&mut sc);

    place_close_ask(&mut sc);
    cancel_close_ask(&mut sc);

    let ask = order_pda(&sc.program_id, &sc.market, CLOSE_ASK_ID);
    let close_ix = build_close_order_ix(&sc, &sc.seller.pubkey(), CLOSE_ASK_ID);
    assert_close_returns_rent(&mut sc.svm, close_ix, &ask, &sc.seller);

    // Closing the order touches neither the refund it had already credited
    // nor the vault that still holds the tokens until settlement.
    let (seller_base, _) = read_user_unsettled(&sc.svm, &sc.seller_market_user);
    assert_eq!(seller_base, CLOSE_QUANTITY * BASE_LOT_SIZE);
    assert_eq!(
        get_token_account_balance(&sc.svm, &sc.base_vault).unwrap(),
        CLOSE_QUANTITY * BASE_LOT_SIZE
    );
}

#[test]
fn close_order_returns_a_filled_orders_rent() {
    let mut sc = full_setup();
    initialize_market_and_users(&mut sc);

    place_close_ask(&mut sc);
    cross_close_ask(&mut sc, CLOSE_QUANTITY);

    // Both the maker's ask and the taker's bid filled in full; each owner
    // closes their own.
    let ask = order_pda(&sc.program_id, &sc.market, CLOSE_ASK_ID);
    let close_ask_ix = build_close_order_ix(&sc, &sc.seller.pubkey(), CLOSE_ASK_ID);
    assert_close_returns_rent(&mut sc.svm, close_ask_ix, &ask, &sc.seller);
    let bid = order_pda(&sc.program_id, &sc.market, CLOSE_BID_ID);
    let close_bid_ix = build_close_order_ix(&sc, &sc.buyer.pubkey(), CLOSE_BID_ID);
    assert_close_returns_rent(&mut sc.svm, close_bid_ix, &bid, &sc.buyer);

    // The fills' credits are untouched: they live on the MarketUser
    // accounts, not on the orders.
    let (buyer_base, _) = read_user_unsettled(&sc.svm, &sc.buyer_market_user);
    assert_eq!(buyer_base, CLOSE_QUANTITY * BASE_LOT_SIZE);
    let gross_quote = CLOSE_PRICE * CLOSE_QUANTITY * QUOTE_LOT_SIZE;
    let (_, seller_quote) = read_user_unsettled(&sc.svm, &sc.seller_market_user);
    assert_eq!(seller_quote, gross_quote - fee_ceil(gross_quote));
}

#[test]
fn close_order_refuses_a_resting_order() {
    let mut sc = full_setup();
    initialize_market_and_users(&mut sc);

    place_close_ask(&mut sc);

    let close_ix = build_close_order_ix(&sc, &sc.seller.pubkey(), CLOSE_ASK_ID);
    let error = failure_text(
        &mut sc.svm,
        vec![close_ix],
        &[&sc.seller],
        &sc.seller.pubkey(),
        "an order resting on the book must not close",
    );
    assert_fails_with(&error, order_book::errors::ErrorCode::OrderNotClosable);
    assert!(account_is_open(
        &sc.svm,
        &order_pda(&sc.program_id, &sc.market, CLOSE_ASK_ID)
    ));
}

#[test]
fn close_order_refuses_a_partially_filled_order() {
    let mut sc = full_setup();
    initialize_market_and_users(&mut sc);

    place_close_ask(&mut sc);
    cross_close_ask(&mut sc, CLOSE_QUANTITY - 1);

    let ask = order_pda(&sc.program_id, &sc.market, CLOSE_ASK_ID);
    let (_, status) = read_order_fill_and_status(&sc.svm, &ask);
    assert_eq!(status, ORDER_STATUS_PARTIALLY_FILLED);

    let close_ix = build_close_order_ix(&sc, &sc.seller.pubkey(), CLOSE_ASK_ID);
    let error = failure_text(
        &mut sc.svm,
        vec![close_ix],
        &[&sc.seller],
        &sc.seller.pubkey(),
        "a partially filled order still rests on the book and must not close",
    );
    assert_fails_with(&error, order_book::errors::ErrorCode::OrderNotClosable);
    assert!(account_is_open(&sc.svm, &ask));
}

#[test]
fn close_order_refuses_a_non_owner() {
    let mut sc = full_setup();
    initialize_market_and_users(&mut sc);

    place_close_ask(&mut sc);
    cancel_close_ask(&mut sc);

    // The order is closable, but only by the seller: the buyer signing for
    // it would be paid the seller's rent.
    let attack_ix = build_close_order_ix(&sc, &sc.buyer.pubkey(), CLOSE_ASK_ID);
    let error = failure_text(
        &mut sc.svm,
        vec![attack_ix],
        &[&sc.buyer],
        &sc.buyer.pubkey(),
        "a non-owner must not close an order",
    );
    assert_fails_with(&error, order_book::errors::ErrorCode::Unauthorized);
    assert!(account_is_open(
        &sc.svm,
        &order_pda(&sc.program_id, &sc.market, CLOSE_ASK_ID)
    ));
}

#[test]
fn close_market_user_returns_rent_when_nothing_is_open_or_owed() {
    let mut sc = full_setup();
    initialize_market_and_users(&mut sc);

    // Place, cancel and settle, so the account has been through a full
    // cycle and is back to nothing open and nothing owed.
    place_close_ask(&mut sc);
    cancel_close_ask(&mut sc);
    settle_seller(&mut sc);
    assert_eq!(read_open_order_count(&sc.svm, &sc.seller_market_user), 0);
    assert_eq!(read_user_unsettled(&sc.svm, &sc.seller_market_user), (0, 0));

    let close_ix = build_close_market_user_ix(&sc, &sc.seller.pubkey(), sc.seller_market_user);
    assert_close_returns_rent(&mut sc.svm, close_ix, &sc.seller_market_user, &sc.seller);

    // The seller can come back to the market: the PDA is free to create
    // again.
    let reinit_ix = build_initialize_market_user_ix(&sc, &sc.seller.pubkey());
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![reinit_ix],
        &[&sc.seller],
        &sc.seller.pubkey(),
        None,
    )
    .unwrap();
    assert!(account_is_open(&sc.svm, &sc.seller_market_user));
}

#[test]
fn close_market_user_refuses_an_open_order() {
    let mut sc = full_setup();
    initialize_market_and_users(&mut sc);

    place_close_ask(&mut sc);

    let close_ix = build_close_market_user_ix(&sc, &sc.seller.pubkey(), sc.seller_market_user);
    let error = failure_text(
        &mut sc.svm,
        vec![close_ix],
        &[&sc.seller],
        &sc.seller.pubkey(),
        "a MarketUser with an open order must not close",
    );
    assert_fails_with(&error, order_book::errors::ErrorCode::MarketUserNotClosable);
    assert!(account_is_open(&sc.svm, &sc.seller_market_user));
}

#[test]
fn close_market_user_refuses_an_unsettled_balance() {
    let mut sc = full_setup();
    initialize_market_and_users(&mut sc);

    // Cancelled but not settled: nothing is open, but the refund is still
    // owed through this account and would be lost with it.
    place_close_ask(&mut sc);
    cancel_close_ask(&mut sc);
    assert_eq!(read_open_order_count(&sc.svm, &sc.seller_market_user), 0);

    let close_ix = build_close_market_user_ix(&sc, &sc.seller.pubkey(), sc.seller_market_user);
    let error = failure_text(
        &mut sc.svm,
        vec![close_ix],
        &[&sc.seller],
        &sc.seller.pubkey(),
        "a MarketUser owed an unsettled balance must not close",
    );
    assert_fails_with(&error, order_book::errors::ErrorCode::MarketUserNotClosable);
    assert!(account_is_open(&sc.svm, &sc.seller_market_user));
}

#[test]
fn close_market_user_refuses_a_non_owner() {
    let mut sc = full_setup();
    initialize_market_and_users(&mut sc);

    // The seller's account is closable, but the buyer signing for it would
    // be paid the seller's rent.
    let attack_ix = build_close_market_user_ix(&sc, &sc.buyer.pubkey(), sc.seller_market_user);
    let error = failure_text(
        &mut sc.svm,
        vec![attack_ix],
        &[&sc.buyer],
        &sc.buyer.pubkey(),
        "a non-owner must not close a MarketUser",
    );
    assert_fails_with(&error, order_book::errors::ErrorCode::Unauthorized);
    assert!(account_is_open(&sc.svm, &sc.seller_market_user));
}

#[test]
fn evicted_order_and_its_owners_market_user_close_after_settling() {
    let mut sc = full_setup();
    initialize_market_and_users(&mut sc);
    let fillers = fill_bid_side(&mut sc);
    let newcomer = create_trader(&mut sc);
    let evicted = &fillers[0];

    // A better bid evicts the worst one, which eviction stamps Cancelled and
    // refunds through its owner's unsettled balance.
    place_bid(
        &mut sc,
        &newcomer,
        ORDERS_PER_SIDE + 1,
        EVICTION_BETTER_BID_PRICE,
        &[(WORST_BID_ORDER_ID, evicted.market_user)],
    )
    .unwrap();
    let worst_order = order_pda(&sc.program_id, &sc.market, WORST_BID_ORDER_ID);
    let (_, status) = read_order_fill_and_status(&sc.svm, &worst_order);
    assert_eq!(status, ORDER_STATUS_CANCELLED);

    // The evicted owner's other bids (IDs 2 through ORDERS_PER_FILLER) still
    // rest, so they cancel those to have nothing open, then settle every
    // refund to have nothing owed.
    for order_id in WORST_BID_ORDER_ID + 1..=ORDERS_PER_FILLER {
        let cancel_ix = build_cancel_order_ix(
            &sc,
            &evicted.keypair.pubkey(),
            evicted.market_user,
            order_id,
        );
        send_transaction_from_instructions(
            &mut sc.svm,
            vec![cancel_ix],
            &[&evicted.keypair],
            &evicted.keypair.pubkey(),
            None,
        )
        .unwrap();
    }
    let settle_ix = build_settle_funds_ix(
        &sc,
        &evicted.keypair.pubkey(),
        evicted.market_user,
        evicted.base_ata,
        evicted.quote_ata,
    );
    send_transaction_from_instructions(
        &mut sc.svm,
        vec![settle_ix],
        &[&evicted.keypair],
        &evicted.keypair.pubkey(),
        None,
    )
    .unwrap();
    assert_eq!(read_open_order_count(&sc.svm, &evicted.market_user), 0);
    assert_eq!(read_user_unsettled(&sc.svm, &evicted.market_user), (0, 0));

    // The evicted order closes to its owner, then the owner's MarketUser.
    let close_order_ix = build_close_order_ix(&sc, &evicted.keypair.pubkey(), WORST_BID_ORDER_ID);
    assert_close_returns_rent(&mut sc.svm, close_order_ix, &worst_order, &evicted.keypair);
    let close_user_ix =
        build_close_market_user_ix(&sc, &evicted.keypair.pubkey(), evicted.market_user);
    assert_close_returns_rent(
        &mut sc.svm,
        close_user_ix,
        &evicted.market_user,
        &evicted.keypair,
    );
}
