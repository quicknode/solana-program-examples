//! quasar-test integration tests. They drive the real program instructions
//! end-to-end: initialize a market, create users, place and cross orders,
//! settle, and withdraw fees, asserting on-chain state and token balances at
//! each step. The pause block checks that `pause_market` stops new orders and
//! nothing else, and that `resume_market` reopens the market. The closing
//! block at the end checks that `close_order` and `close_market_user` give a
//! finished order's and an idle user's rent back to the owner, and refuse
//! while anything still rests or is owed.

use {
    quasar_lang::{
        Address,
        client::Instruction,
        prelude::ProgramError,
        sysvar::{Rent, SysvarData},
        wrapper::ProgramId,
    },
    quasar_order_book::{
        ID, InitializeMarketArgs, PlaceOrderArgs,
        errors::OrderBookError,
        state::{Market, MarketUser, ORDER_BOOK_ACCOUNT_SIZE, Order, OrderStatus},
    },
    quasar_spl::token::Token,
    quasar_test::{Outcome, Test},
    solana_program_option::COption,
    solana_program_pack::Pack,
    spl_token_interface::state::{Account as TokenAccount, AccountState, Mint},
};

const SYSTEM: Address = Address::new_from_array([0; 32]);
// A wallet's starting balance, 10 SOL.
const WALLET_LAMPORTS: u64 = 10_000_000_000;

// --- Market parameters used across the tests: NVDAx (8 decimals onchain,
// https://explorer.solana.com/address/Xsc9qvGR1efVDFGLrVsmkzv3qi45LTBjeUKSPmx9qEh)
// over USDC (6 decimals). base_lot_size = 10^(8-6) = 100, quote_lot_size = 1,
// so `price` reads as quote units per base lot. ---
const FEE_BASIS_POINTS: u16 = 100; // 1%
const TICK_SIZE: u64 = 1;
const BASE_LOT_SIZE: u64 = 100;
const QUOTE_LOT_SIZE: u64 = 1;
const MIN_ORDER_SIZE: u64 = 1;
const BASE_DECIMALS: u8 = 8;
const QUOTE_DECIMALS: u8 = 6;

// Deterministic addresses keep tests independent of discovery order.
const AUTHORITY: Address = Address::new_from_array([1; 32]);
const BASE_MINT: Address = Address::new_from_array([2; 32]);
const QUOTE_MINT: Address = Address::new_from_array([3; 32]);
const ORDER_BOOK: Address = Address::new_from_array([4; 32]);
const MAKER: Address = Address::new_from_array([8; 32]);
const TAKER: Address = Address::new_from_array([9; 32]);
const MAKER_BASE: Address = Address::new_from_array([10; 32]);
const MAKER_QUOTE: Address = Address::new_from_array([11; 32]);
const TAKER_BASE: Address = Address::new_from_array([12; 32]);
const TAKER_QUOTE: Address = Address::new_from_array([13; 32]);
const AUTHORITY_QUOTE: Address = Address::new_from_array([14; 32]);
const ATTACKER: Address = Address::new_from_array([15; 32]);
const ATTACKER_QUOTE: Address = Address::new_from_array([16; 32]);
const ALICE: Address = Address::new_from_array([17; 32]);
// Order book accounts for the extra markets the open-creation tests create.
const ALICE_ORDER_BOOK: Address = Address::new_from_array([18; 32]);
const ALICE_SECOND_ORDER_BOOK: Address = Address::new_from_array([19; 32]);
const ATTACKER_ORDER_BOOK: Address = Address::new_from_array([20; 32]);

// The number the test authority picks for its market. It is one of the seeds
// of the market's address, next to the two tokens and the creator.
const MARKET_ID: u64 = 1;
// The System Program's `AccountAlreadyInUse` error: creating an account at an
// address that already holds one.
const SYSTEM_ACCOUNT_ALREADY_IN_USE: u32 = 0;
// The taker fee Mallory sets on her own markets: 100%.
const MALLORY_FEE_BASIS_POINTS: u16 = 10_000;

/// The program and classic SPL Token. The System Program and the Clock and
/// Rent sysvars are always there.
fn new_test() -> Test {
    let mut test = Test::new(ID, "quasar_order_book");
    test.add_elf(Token::ID, Test::spl_token_elf());
    test
}

/// Reads of the harness's accounts that the tests share.
trait World {
    /// A token account's balance.
    fn tokens(&self, key: Address) -> u64;
}

impl World for Test {
    fn tokens(&self, key: Address) -> u64 {
        TokenAccount::unpack(self.data(&key))
            .unwrap_or_else(|error| panic!("{key} is not a token account: {error}"))
            .amount
    }
}

/// Solana's closed-account state: no lamports, no data, owned by the System
/// Program.
fn assert_closed(test: &Test, key: Address) {
    assert_eq!(
        test.lamports(&key),
        0,
        "closed account still holds lamports"
    );
    assert!(
        test.data(&key).is_empty(),
        "closed account still holds data"
    );
    assert_eq!(
        test.owner(&key),
        SYSTEM,
        "closed account is not system-owned"
    );
}

fn add_wallet(test: &mut Test, key: Address) {
    test.set(key, SYSTEM, WALLET_LAMPORTS, vec![]);
}

/// An account an instruction will create: every account an instruction names
/// must exist in the test, so it starts as an empty system account. Leaves an
/// account that already exists as it is.
fn add_empty(test: &mut Test, key: Address) {
    if !test.state().iter().any(|(known, ..)| *known == key) {
        test.set(key, SYSTEM, 0, vec![]);
    }
}

fn add_mint(test: &mut Test, key: Address, supply: u64, decimals: u8) {
    let mut data = vec![0; Mint::LEN];
    Mint {
        mint_authority: COption::Some(AUTHORITY),
        supply,
        decimals,
        is_initialized: true,
        freeze_authority: COption::None,
    }
    .pack_into_slice(&mut data);
    let lamports = test.rent(Mint::LEN);
    test.set(key, Token::ID, lamports, data);
}

fn add_token_account(test: &mut Test, key: Address, mint: Address, owner: Address, amount: u64) {
    let mut data = vec![0; TokenAccount::LEN];
    TokenAccount {
        mint,
        owner,
        amount,
        state: AccountState::Initialized,
        ..TokenAccount::default()
    }
    .pack_into_slice(&mut data);
    let lamports = test.rent(TokenAccount::LEN);
    test.set(key, Token::ID, lamports, data);
}

fn pda(seeds: &[&[u8]]) -> Address {
    Address::find_program_address(seeds, &ID).0
}

/// A market's address comes from its two tokens, its creator's address and
/// the number the creator picked.
fn market_address_of(creator: Address, market_id: u64) -> Address {
    pda(&[
        b"market",
        BASE_MINT.as_ref(),
        QUOTE_MINT.as_ref(),
        creator.as_ref(),
        &market_id.to_le_bytes(),
    ])
}

/// The market `AUTHORITY` creates under `MARKET_ID`.
fn market_address() -> Address {
    market_address_of(AUTHORITY, MARKET_ID)
}

fn order_address(market: &Address, order_id: u64) -> Address {
    pda(&[b"order", market.as_ref(), &order_id.to_le_bytes()])
}

fn market_user_address(market: &Address, owner: &Address) -> Address {
    pda(&[b"market_user", market.as_ref(), owner.as_ref()])
}

/// A pre-created order-book account. The ~180 KB order book cannot be created
/// via inner CPI (10 KB cap), so the client pre-creates it program-owned and
/// zeroed; this fixture stands in for that `create_account` call.
fn add_order_book(test: &mut Test, key: Address) {
    test.set(key, ID, 5_000_000_000, vec![0u8; ORDER_BOOK_ACCOUNT_SIZE]);
}

/// Register the authority, both mints and the pre-created order-book account:
/// everything `initialize_market` needs for `AUTHORITY`'s market.
fn add_market_prerequisites(test: &mut Test) {
    add_wallet(test, AUTHORITY);
    add_mint(test, BASE_MINT, 1_000_000_000_000, BASE_DECIMALS);
    add_mint(test, QUOTE_MINT, 1_000_000_000_000, QUOTE_DECIMALS);
    add_order_book(test, ORDER_BOOK);
}

/// Send `initialize_market` for the test pair, signed by `authority`, under
/// `MARKET_ID` and with `ORDER_BOOK` as its order book.
fn send_initialize_market(test: &mut Test, authority: Address, fee_basis_points: u16) -> Outcome {
    send_initialize_market_as(test, authority, MARKET_ID, ORDER_BOOK, fee_basis_points)
}

/// Send `initialize_market` for the test pair with any creator, market id and
/// order book, with the test lot sizes and `fee_basis_points`. The market and
/// its vaults are derived here, as a client would derive them.
fn send_initialize_market_as(
    test: &mut Test,
    creator: Address,
    market_id: u64,
    order_book: Address,
    fee_basis_points: u16,
) -> Outcome {
    let market = market_address_of(creator, market_id);
    let vaults = vaults(market);
    for key in [market, vaults.base, vaults.quote, vaults.fee] {
        add_empty(test, key);
    }
    let accounts = (
        creator,
        market,
        order_book,
        BASE_MINT,
        QUOTE_MINT,
        vaults.base,
        vaults.quote,
        vaults.fee,
        Rent::ID,
        Token::ID,
        SYSTEM,
    );
    test.run(quasar_order_book::initialize_market::instruction(
        accounts,
        InitializeMarketArgs {
            fee_basis_points,
            tick_size: TICK_SIZE,
            base_lot_size: BASE_LOT_SIZE,
            quote_lot_size: QUOTE_LOT_SIZE,
            min_order_size: MIN_ORDER_SIZE,
            market_id,
        },
    ))
}

/// Set up the prerequisites and initialize the market. Returns the Market PDA.
fn init_market(test: &mut Test) -> Address {
    add_market_prerequisites(test);
    send_initialize_market(test, AUTHORITY, FEE_BASIS_POINTS).succeeds();
    market_address()
}

/// The market's three vaults. They are PDAs of the market, so a client derives
/// them rather than choosing them.
struct Vaults {
    base: Address,
    quote: Address,
    fee: Address,
}

fn vaults(market: Address) -> Vaults {
    Vaults {
        base: pda(&[b"base_vault", market.as_ref()]),
        quote: pda(&[b"quote_vault", market.as_ref()]),
        fee: pda(&[b"fee_vault", market.as_ref()]),
    }
}

fn initialize_market_user_instruction(market: Address, owner: Address) -> Instruction {
    let market_user = market_user_address(&market, &owner);
    quasar_order_book::initialize_market_user::instruction(
        (owner, market, market_user, Rent::ID, SYSTEM),
        (),
    )
}

/// `initialize_market_user` for an owner who already has a wallet.
fn run_initialize_market_user(test: &mut Test, market: Address, owner: Address) -> Outcome {
    add_empty(test, market_user_address(&market, &owner));
    test.run(initialize_market_user_instruction(market, owner))
}

fn initialize_market_user(test: &mut Test, market: Address, owner: Address) -> Address {
    add_wallet(test, owner);
    run_initialize_market_user(test, market, owner).succeeds();
    market_user_address(&market, &owner)
}

/// `place_order`, with `remaining` as the accounts after the declared ones.
#[allow(clippy::too_many_arguments)]
fn place_order_with(
    test: &mut Test,
    market: Address,
    owner: Address,
    user_base_account: Address,
    user_quote_account: Address,
    side: u8,
    price: u64,
    quantity: u64,
    order_id: u64,
    remaining: Vec<Address>,
) -> Outcome {
    let order = order_address(&market, order_id);
    add_empty(test, order);
    let vaults = vaults(market);
    let accounts = (
        market,
        ORDER_BOOK,
        order,
        market_user_address(&market, &owner),
        vaults.base,
        vaults.quote,
        vaults.fee,
        user_base_account,
        user_quote_account,
        BASE_MINT,
        QUOTE_MINT,
        owner,
        Rent::ID,
        Token::ID,
        SYSTEM,
        remaining,
    );
    test.run(quasar_order_book::place_order::instruction(
        accounts,
        PlaceOrderArgs {
            side,
            price,
            quantity,
            order_id,
        },
    ))
}

#[allow(clippy::too_many_arguments)]
fn place_order(
    test: &mut Test,
    market: Address,
    owner: Address,
    user_base_account: Address,
    user_quote_account: Address,
    side: u8,
    price: u64,
    quantity: u64,
    order_id: u64,
    makers: &[(Address, Address)],
) -> Outcome {
    // Resting maker orders to cross arrive as remaining accounts, in pairs of
    // (maker_order, maker_market_user), in price-time priority.
    let mut remaining = Vec::new();
    for (maker_order, maker_market_user) in makers {
        remaining.push(*maker_order);
        remaining.push(*maker_market_user);
    }
    place_order_with(
        test,
        market,
        owner,
        user_base_account,
        user_quote_account,
        side,
        price,
        quantity,
        order_id,
        remaining,
    )
}

fn settle_funds_instruction(
    market: Address,
    owner: Address,
    user_base_account: Address,
    user_quote_account: Address,
) -> Instruction {
    let vaults = vaults(market);
    quasar_order_book::settle_funds::instruction(
        (
            owner,
            market,
            market_user_address(&market, &owner),
            vaults.base,
            vaults.quote,
            user_base_account,
            user_quote_account,
            BASE_MINT,
            QUOTE_MINT,
            Token::ID,
        ),
        (),
    )
}

fn settle_funds(
    test: &mut Test,
    market: Address,
    owner: Address,
    user_base_account: Address,
    user_quote_account: Address,
) -> Outcome {
    test.run(settle_funds_instruction(
        market,
        owner,
        user_base_account,
        user_quote_account,
    ))
}

fn cancel_order_instruction(market: Address, order_id: u64, owner: Address) -> Instruction {
    quasar_order_book::cancel_order::instruction(
        (
            market,
            ORDER_BOOK,
            order_address(&market, order_id),
            market_user_address(&market, &owner),
            owner,
        ),
        (),
    )
}

fn cancel_order(test: &mut Test, market: Address, order_id: u64, owner: Address) -> Outcome {
    test.run(cancel_order_instruction(market, order_id, owner))
}

fn withdraw_fees(
    test: &mut Test,
    market: Address,
    authority_quote_account: Address,
    authority: Address,
) -> Outcome {
    let fee_vault = vaults(market).fee;
    test.run(quasar_order_book::withdraw_fees::instruction(
        (
            market,
            fee_vault,
            authority_quote_account,
            QUOTE_MINT,
            authority,
            Token::ID,
        ),
        (),
    ))
}

fn pause_market(test: &mut Test, market: Address, authority: Address) -> Outcome {
    test.run(quasar_order_book::pause_market::instruction(
        (market, authority),
        (),
    ))
}

fn resume_market(test: &mut Test, market: Address, authority: Address) -> Outcome {
    test.run(quasar_order_book::resume_market::instruction(
        (market, authority),
        (),
    ))
}

#[test]
fn initialize_market_stamps_market_and_order_book() {
    let test = &mut new_test();
    let market = init_market(test);

    // Market state records the pair, vaults, and parameters. The vaults it
    // records are the market's PDAs, not addresses the client chose.
    let vaults = vaults(market);
    let state = test.read::<Market>(&market);
    assert_eq!(state.authority, AUTHORITY, "authority");
    assert_eq!(state.market_id, MARKET_ID, "market_id");
    assert_eq!(state.base_mint, BASE_MINT, "base_mint");
    assert_eq!(state.quote_mint, QUOTE_MINT, "quote_mint");
    assert_eq!(state.base_vault, vaults.base, "base_vault");
    assert_eq!(state.quote_vault, vaults.quote, "quote_vault");
    assert_eq!(state.fee_vault, vaults.fee, "fee_vault");
    assert_eq!(state.order_book, ORDER_BOOK, "order_book");
    assert_eq!(state.fee_basis_points, FEE_BASIS_POINTS);

    // Order-book discriminator + next_order_id == 1. The byte layout IS the
    // point here (hand-rolled zero-copy slab): disc(8) then market(32),
    // bids_root(8), asks_root(8), next_order_id(8)...
    let order_book = test.data(&ORDER_BOOK);
    assert_eq!(&order_book[0..8], b"ORDRBOOK", "order-book discriminator");
    let next_order_id_offset = 8 + 32 + 8 + 8;
    let mut id_bytes = [0u8; 8];
    id_bytes.copy_from_slice(&order_book[next_order_id_offset..next_order_id_offset + 8]);
    assert_eq!(u64::from_le_bytes(id_bytes), 1, "next_order_id starts at 1");
}

// --- Open market creation: any wallet can create a market, and the market's
// address includes the creator and a number the creator picks ---

/// Mallory (`ATTACKER`) creates a market for the test pair first, with a 100%
/// taker fee, under the same market id Alice is about to use. Alice then
/// creates her market for the same pair with that id. Both succeed and the
/// two markets have different addresses, because each address includes its
/// creator. Each market records its own creator as authority and its own fee,
/// so Mallory going first changed nothing about Alice's market.
#[test]
fn each_creator_gets_their_own_market_for_a_pair() {
    let test = &mut new_test();
    add_market_prerequisites(test);
    for (wallet, order_book) in [(ALICE, ALICE_ORDER_BOOK), (ATTACKER, ATTACKER_ORDER_BOOK)] {
        add_wallet(test, wallet);
        add_order_book(test, order_book);
    }

    send_initialize_market_as(
        test,
        ATTACKER,
        MARKET_ID,
        ATTACKER_ORDER_BOOK,
        MALLORY_FEE_BASIS_POINTS,
    )
    .succeeds();
    send_initialize_market_as(test, ALICE, MARKET_ID, ALICE_ORDER_BOOK, FEE_BASIS_POINTS)
        .succeeds();

    let alice_market = market_address_of(ALICE, MARKET_ID);
    let mallory_market = market_address_of(ATTACKER, MARKET_ID);
    assert_ne!(alice_market, mallory_market);

    let alice_state = test.read::<Market>(&alice_market);
    assert_eq!(alice_state.authority, ALICE);
    assert_eq!(alice_state.fee_basis_points, FEE_BASIS_POINTS);
    assert_eq!(alice_state.market_id, MARKET_ID);
    assert_eq!(alice_state.order_book, ALICE_ORDER_BOOK);

    let mallory_state = test.read::<Market>(&mallory_market);
    assert_eq!(mallory_state.authority, ATTACKER);
    assert_eq!(mallory_state.fee_basis_points, MALLORY_FEE_BASIS_POINTS);
    assert_eq!(mallory_state.market_id, MARKET_ID);
    assert_eq!(mallory_state.order_book, ATTACKER_ORDER_BOOK);
}

/// Alice creates two markets for the same token pair by picking a different
/// market id for the second. They have different addresses, and each records
/// its own id and fee.
#[test]
fn one_creator_can_create_two_markets_for_a_pair() {
    const SECOND_MARKET_ID: u64 = MARKET_ID + 1;
    const SECOND_FEE_BASIS_POINTS: u16 = 25;

    let test = &mut new_test();
    add_market_prerequisites(test);
    add_wallet(test, ALICE);
    add_order_book(test, ALICE_ORDER_BOOK);
    add_order_book(test, ALICE_SECOND_ORDER_BOOK);

    send_initialize_market_as(test, ALICE, MARKET_ID, ALICE_ORDER_BOOK, FEE_BASIS_POINTS)
        .succeeds();
    send_initialize_market_as(
        test,
        ALICE,
        SECOND_MARKET_ID,
        ALICE_SECOND_ORDER_BOOK,
        SECOND_FEE_BASIS_POINTS,
    )
    .succeeds();

    let first_market = market_address_of(ALICE, MARKET_ID);
    let second_market = market_address_of(ALICE, SECOND_MARKET_ID);
    assert_ne!(first_market, second_market);
    for (market, market_id, fee_basis_points) in [
        (first_market, MARKET_ID, FEE_BASIS_POINTS),
        (second_market, SECOND_MARKET_ID, SECOND_FEE_BASIS_POINTS),
    ] {
        let state = test.read::<Market>(&market);
        assert_eq!(state.authority, ALICE);
        assert_eq!(state.market_id, market_id);
        assert_eq!(state.fee_basis_points, fee_basis_points);
    }
}

/// Alice creates a market, then sends `initialize_market` again for the same
/// pair and market id, with a new order book account and a different fee.
/// The market's address is already taken, so the System Program refuses to
/// create it again with its `AccountAlreadyInUse` error, and the first market
/// keeps its fee.
#[test]
fn creating_the_same_market_twice_fails() {
    let test = &mut new_test();
    add_market_prerequisites(test);
    add_wallet(test, ALICE);
    add_order_book(test, ALICE_ORDER_BOOK);
    add_order_book(test, ALICE_SECOND_ORDER_BOOK);
    let market = market_address_of(ALICE, MARKET_ID);

    send_initialize_market_as(test, ALICE, MARKET_ID, ALICE_ORDER_BOOK, FEE_BASIS_POINTS)
        .succeeds();

    let outcome = send_initialize_market_as(
        test,
        ALICE,
        MARKET_ID,
        ALICE_SECOND_ORDER_BOOK,
        MALLORY_FEE_BASIS_POINTS,
    )
    .fails(ProgramError::Custom(SYSTEM_ACCOUNT_ALREADY_IN_USE));
    let named_in_log = outcome
        .logs()
        .iter()
        .any(|log| log.contains(&market.to_string()) && log.contains("already in use"));
    assert!(
        named_in_log,
        "expected a log saying {market} is already in use, got: {:?}",
        outcome.logs()
    );
    assert_eq!(
        test.read::<Market>(&market).fee_basis_points,
        FEE_BASIS_POINTS
    );
}

/// Maria's market (`AUTHORITY`) and Mallory's market (`ATTACKER`) are for the
/// same token pair and use the same market id. Mallory is the authority of
/// her own market only: when she signs `pause_market` or `withdraw_fees` for
/// Maria's market she gets `NotMarketAuthority`, and Maria's market stays
/// active. Pausing her own market works and leaves Maria's active.
#[test]
fn creator_of_one_market_is_not_the_authority_of_another() {
    let test = &mut new_test();
    let market = init_market(test);
    add_wallet(test, ATTACKER);
    add_order_book(test, ATTACKER_ORDER_BOOK);
    add_token_account(test, ATTACKER_QUOTE, QUOTE_MINT, ATTACKER, 0);
    send_initialize_market_as(
        test,
        ATTACKER,
        MARKET_ID,
        ATTACKER_ORDER_BOOK,
        MALLORY_FEE_BASIS_POINTS,
    )
    .succeeds();
    let mallory_market = market_address_of(ATTACKER, MARKET_ID);

    pause_market(test, market, ATTACKER).fails(OrderBookError::NotMarketAuthority);
    withdraw_fees(test, market, ATTACKER_QUOTE, ATTACKER).fails(OrderBookError::NotMarketAuthority);
    assert!(test.read::<Market>(&market).is_active);

    pause_market(test, mallory_market, ATTACKER).succeeds();
    assert!(!test.read::<Market>(&mallory_market).is_active);
    assert!(test.read::<Market>(&market).is_active);
}

#[test]
fn initialize_market_user_starts_with_empty_balances() {
    let test = &mut new_test();
    let market = init_market(test);
    let market_user = initialize_market_user(test, market, MAKER);

    let state = test.read::<MarketUser>(&market_user);
    assert_eq!(state.market, market, "market");
    assert_eq!(state.owner, MAKER, "owner");
    assert_eq!(state.unsettled_base, 0);
    assert_eq!(state.unsettled_quote, 0);
    assert_eq!(state.open_orders_len, 0);
}

/// Full lifecycle: a maker rests an ask, a taker bid crosses it fully, both
/// settle, and the authority withdraws the fee. Prices in the NVDAx/USDC lot
/// model: ask 5 lots @ 100 -> gross 500 quote, 1% fee = 5, maker nets 495
/// quote, taker receives 500 raw base.
#[test]
fn place_match_settle_withdraw_moves_tokens_and_fees() {
    let test = &mut new_test();
    let market = init_market(test);
    let maker_market_user = initialize_market_user(test, market, MAKER);
    let taker_market_user = initialize_market_user(test, market, TAKER);

    // Maker sells 5 base lots (locks 5 * 100 = 500 raw base); taker buys 5
    // lots at 100 (locks 100 * 5 * 1 = 500 raw quote).
    const PRICE: u64 = 100;
    const QUANTITY: u64 = 5;
    const MAKER_BASE_LOCK: u64 = QUANTITY * BASE_LOT_SIZE; // 500
    const TAKER_QUOTE_LOCK: u64 = PRICE * QUANTITY * QUOTE_LOT_SIZE; // 500
    const GROSS_QUOTE: u64 = PRICE * QUANTITY * QUOTE_LOT_SIZE; // 500
    const FEE_QUOTE: u64 = 5; // ceil(500 * 100 / 10000)
    const MAKER_NET_QUOTE: u64 = GROSS_QUOTE - FEE_QUOTE; // 495

    add_token_account(test, MAKER_BASE, BASE_MINT, MAKER, MAKER_BASE_LOCK);
    add_token_account(test, MAKER_QUOTE, QUOTE_MINT, MAKER, 0);
    add_token_account(test, TAKER_BASE, BASE_MINT, TAKER, 0);
    add_token_account(test, TAKER_QUOTE, QUOTE_MINT, TAKER, TAKER_QUOTE_LOCK);
    // Fee withdrawal destination.
    add_token_account(test, AUTHORITY_QUOTE, QUOTE_MINT, AUTHORITY, 0);

    let maker_order = order_address(&market, 1);
    let taker_order = order_address(&market, 2);

    // Maker ask (id 1) rests on the book.
    place_order(
        test,
        market,
        MAKER,
        MAKER_BASE,
        MAKER_QUOTE,
        1,
        PRICE,
        QUANTITY,
        1,
        &[],
    )
    .succeeds();
    // Taker bid (id 2) crosses the maker ask; maker accounts supplied as
    // remaining accounts.
    place_order(
        test,
        market,
        TAKER,
        TAKER_BASE,
        TAKER_QUOTE,
        0,
        PRICE,
        QUANTITY,
        2,
        &[(maker_order, maker_market_user)],
    )
    .succeeds();
    // Both settle, then the authority sweeps the fee vault.
    settle_funds(test, market, MAKER, MAKER_BASE, MAKER_QUOTE).succeeds();
    settle_funds(test, market, TAKER, TAKER_BASE, TAKER_QUOTE).succeeds();
    let vaults = vaults(market);
    withdraw_fees(test, market, AUTHORITY_QUOTE, AUTHORITY).succeeds();

    // Both orders fully filled.
    let maker_state = test.read::<Order>(&maker_order);
    assert_eq!(maker_state.status, OrderStatus::Filled as u8);
    assert_eq!(maker_state.filled_quantity, QUANTITY);
    let taker_state = test.read::<Order>(&taker_order);
    assert_eq!(taker_state.status, OrderStatus::Filled as u8);
    assert_eq!(taker_state.filled_quantity, QUANTITY);

    // Maker's open-orders list emptied when its resting order fully filled.
    assert_eq!(
        test.read::<MarketUser>(&maker_market_user).open_orders_len,
        0
    );
    let _ = taker_market_user;

    // Settlement moved tokens: maker received net quote, taker received base.
    assert_eq!(test.tokens(MAKER_QUOTE), MAKER_NET_QUOTE);
    assert_eq!(test.tokens(TAKER_BASE), MAKER_BASE_LOCK);

    // Fee swept to the authority.
    assert_eq!(test.tokens(AUTHORITY_QUOTE), FEE_QUOTE);
    assert_eq!(test.tokens(vaults.fee), 0);

    // Vaults drained after settlement (maker sold all base, taker paid gross).
    assert_eq!(test.tokens(vaults.base), 0);
    assert_eq!(test.tokens(vaults.quote), 0);
}

/// Cancelling a resting order credits the locked base back to the owner's
/// unsettled balance and marks the order cancelled.
#[test]
fn cancel_order_credits_the_locked_base_back() {
    let test = &mut new_test();
    let market = init_market(test);
    let maker_market_user = initialize_market_user(test, market, MAKER);

    const PRICE: u64 = 100;
    const QUANTITY: u64 = 5;
    const MAKER_BASE_LOCK: u64 = QUANTITY * BASE_LOT_SIZE;

    add_token_account(test, MAKER_BASE, BASE_MINT, MAKER, MAKER_BASE_LOCK);
    add_token_account(test, MAKER_QUOTE, QUOTE_MINT, MAKER, 0);

    let maker_order = order_address(&market, 1);
    place_order(
        test,
        market,
        MAKER,
        MAKER_BASE,
        MAKER_QUOTE,
        1,
        PRICE,
        QUANTITY,
        1,
        &[],
    )
    .succeeds();

    cancel_order(test, market, 1, MAKER).succeeds();

    assert_eq!(
        test.read::<Order>(&maker_order).status,
        OrderStatus::Cancelled as u8
    );

    // The locked base is credited back to the owner's unsettled balance and
    // the open-order slot is freed.
    let market_user = test.read::<MarketUser>(&maker_market_user);
    assert_eq!(market_user.unsettled_base, MAKER_BASE_LOCK);
    assert_eq!(market_user.open_orders_len, 0);
}

/// A non-authority signer cannot withdraw the fee vault.
#[test]
fn withdraw_fees_rejects_a_non_authority_signer() {
    let test = &mut new_test();
    let market = init_market(test);
    add_wallet(test, ATTACKER);
    add_token_account(test, ATTACKER_QUOTE, QUOTE_MINT, ATTACKER, 0);

    withdraw_fees(test, market, ATTACKER_QUOTE, ATTACKER).fails(OrderBookError::NotMarketAuthority);
}

// --- Eviction: a full side makes room for a better order ---
//
// A side's 1024 tree nodes hold 512 resting orders, because every order after
// the first adds a leaf and an inner node. These tests fill the bid side with
// 512 one-lot bids, one per price from EVICTION_WORST_BID_PRICE upward, so the
// worst bid is the first one placed: order ID 1, at the lowest price.

const BID: u8 = 0;
const ORDERS_PER_SIDE: u64 = 512;
// One under the 20-order cap, so every filler can still place an order of
// their own (the self-eviction test needs that).
const ORDERS_PER_FILLER: u64 = 19;
const EVICTION_WORST_BID_PRICE: u64 = 100;
const EVICTION_ORDER_QUANTITY: u64 = 1;
const EVICTION_BETTER_BID_PRICE: u64 = 10_000;
const WORST_BID_ORDER_ID: u64 = 1;
const EVICTION_TRADER_QUOTE: u64 = 1_000_000_000;

struct Trader {
    owner: Address,
    market_user: Address,
    base: Address,
    quote: Address,
}

/// A distinct address per trader and role, clear of the fixed addresses above.
fn trader_address(index: u8, role: u8) -> Address {
    let mut bytes = [0u8; 32];
    bytes[0] = 200;
    bytes[1] = index;
    bytes[2] = role;
    Address::new_from_array(bytes)
}

/// A funded trader with a MarketUser.
fn create_trader(test: &mut Test, market: Address, index: u8) -> Trader {
    let owner = trader_address(index, 1);
    let base = trader_address(index, 2);
    let quote = trader_address(index, 3);
    let market_user = initialize_market_user(test, market, owner);
    add_token_account(test, base, BASE_MINT, owner, 0);
    add_token_account(test, quote, QUOTE_MINT, owner, EVICTION_TRADER_QUOTE);
    Trader {
        owner,
        market_user,
        base,
        quote,
    }
}

/// Fill the bid side to capacity. Returns the fillers in order; the first one
/// owns the worst bid, `WORST_BID_ORDER_ID`.
fn fill_bid_side(test: &mut Test, market: Address) -> Vec<Trader> {
    let mut fillers: Vec<Trader> = Vec::new();
    for order_id in 1..=ORDERS_PER_SIDE {
        if (order_id - 1) % ORDERS_PER_FILLER == 0 {
            let index = fillers.len() as u8;
            fillers.push(create_trader(test, market, index));
        }
        let filler = fillers.last().unwrap();
        let (owner, base, quote) = (filler.owner, filler.base, filler.quote);
        place_order(
            test,
            market,
            owner,
            base,
            quote,
            BID,
            EVICTION_WORST_BID_PRICE + (order_id - 1),
            EVICTION_ORDER_QUANTITY,
            order_id,
            &[],
        )
        .succeeds();
    }
    fillers
}

/// Place a one-lot bid, passing `evicted` as the accounts after the (empty)
/// maker pairs.
fn place_bid(
    test: &mut Test,
    market: Address,
    trader: &Trader,
    order_id: u64,
    price: u64,
    evicted: &[Address],
) -> Outcome {
    place_order_with(
        test,
        market,
        trader.owner,
        trader.base,
        trader.quote,
        BID,
        price,
        EVICTION_ORDER_QUANTITY,
        order_id,
        evicted.to_vec(),
    )
}

#[test]
fn full_side_refuses_an_order_no_better_than_its_worst() {
    let test = &mut new_test();
    let market = init_market(test);
    let fillers = fill_bid_side(test, market);
    let worst_order = order_address(&market, WORST_BID_ORDER_ID);

    // Worse than the worst bid, and equal to it: equal is not better, because
    // the resting bid got there first.
    for price in [EVICTION_WORST_BID_PRICE - 1, EVICTION_WORST_BID_PRICE] {
        place_bid(
            test,
            market,
            &fillers[1],
            ORDERS_PER_SIDE + 1,
            price,
            &[worst_order, fillers[0].market_user],
        )
        .fails(OrderBookError::OrderBookFull);
    }
    assert_eq!(
        test.read::<Order>(&worst_order).status,
        OrderStatus::Open as u8
    );
}

#[test]
fn better_order_evicts_the_worst_and_rests() {
    let test = &mut new_test();
    let market = init_market(test);
    let fillers = fill_bid_side(test, market);
    let newcomer = create_trader(test, market, 100);
    let new_order_id = ORDERS_PER_SIDE + 1;
    let worst_order = order_address(&market, WORST_BID_ORDER_ID);

    place_bid(
        test,
        market,
        &newcomer,
        new_order_id,
        EVICTION_BETTER_BID_PRICE,
        &[worst_order, fillers[0].market_user],
    )
    .succeeds();

    assert_eq!(
        test.read::<Order>(&worst_order).status,
        OrderStatus::Cancelled as u8
    );
    // The evicted bid's whole lock is owed back to its owner, exactly as a
    // cancel would owe it.
    let evicted_user = test.read::<MarketUser>(&fillers[0].market_user);
    assert_eq!(
        evicted_user.unsettled_quote,
        EVICTION_WORST_BID_PRICE * EVICTION_ORDER_QUANTITY * QUOTE_LOT_SIZE
    );
    assert_eq!(evicted_user.open_orders_len as u64, ORDERS_PER_FILLER - 1);

    let new_order = order_address(&market, new_order_id);
    assert_eq!(
        test.read::<Order>(&new_order).status,
        OrderStatus::Open as u8
    );
    assert_eq!(
        test.read::<MarketUser>(&newcomer.market_user)
            .open_orders_len,
        1
    );

    // The side is still full, and its worst bid is now order 2, one tick up.
    let second_worst = order_address(&market, WORST_BID_ORDER_ID + 1);
    place_bid(
        test,
        market,
        &newcomer,
        new_order_id + 1,
        EVICTION_WORST_BID_PRICE + 1,
        &[second_worst, fillers[0].market_user],
    )
    .fails(OrderBookError::OrderBookFull);
}

#[test]
fn evicted_maker_settles_their_refund() {
    let test = &mut new_test();
    let market = init_market(test);
    let fillers = fill_bid_side(test, market);
    let newcomer = create_trader(test, market, 100);
    let evicted = &fillers[0];
    let worst_order = order_address(&market, WORST_BID_ORDER_ID);
    let quote_before = test.tokens(evicted.quote);

    place_bid(
        test,
        market,
        &newcomer,
        ORDERS_PER_SIDE + 1,
        EVICTION_BETTER_BID_PRICE,
        &[worst_order, evicted.market_user],
    )
    .succeeds();
    settle_funds(test, market, evicted.owner, evicted.base, evicted.quote).succeeds();

    assert_eq!(
        test.tokens(evicted.quote) - quote_before,
        EVICTION_WORST_BID_PRICE * EVICTION_ORDER_QUANTITY * QUOTE_LOT_SIZE
    );
    let evicted_user = test.read::<MarketUser>(&evicted.market_user);
    assert_eq!(evicted_user.unsettled_base, 0);
    assert_eq!(evicted_user.unsettled_quote, 0);
}

#[test]
fn eviction_rejects_missing_or_wrong_evicted_accounts() {
    let test = &mut new_test();
    let market = init_market(test);
    let fillers = fill_bid_side(test, market);
    let newcomer = create_trader(test, market, 100);
    let new_order_id = ORDERS_PER_SIDE + 1;
    let worst_order = order_address(&market, WORST_BID_ORDER_ID);
    let second_worst = order_address(&market, WORST_BID_ORDER_ID + 1);

    place_bid(
        test,
        market,
        &newcomer,
        new_order_id,
        EVICTION_BETTER_BID_PRICE,
        &[],
    )
    .fails(OrderBookError::MissingEvictedAccounts);

    // Order 2 is resting, but it is not the worst bid.
    place_bid(
        test,
        market,
        &newcomer,
        new_order_id,
        EVICTION_BETTER_BID_PRICE,
        &[second_worst, fillers[0].market_user],
    )
    .fails(OrderBookError::EvictedAccountMismatch);

    // The right order, with someone else's MarketUser to credit.
    place_bid(
        test,
        market,
        &newcomer,
        new_order_id,
        EVICTION_BETTER_BID_PRICE,
        &[worst_order, fillers[1].market_user],
    )
    .fails(OrderBookError::EvictedAccountMismatch);

    assert_eq!(
        test.read::<Order>(&worst_order).status,
        OrderStatus::Open as u8
    );
}

#[test]
fn trader_can_evict_their_own_worst_order() {
    let test = &mut new_test();
    let market = init_market(test);
    let fillers = fill_bid_side(test, market);
    let owner = &fillers[0];
    let worst_order = order_address(&market, WORST_BID_ORDER_ID);

    // Only the evicted order is passed: the owner's MarketUser is already the
    // instruction's `market_user`.
    place_bid(
        test,
        market,
        owner,
        ORDERS_PER_SIDE + 1,
        EVICTION_BETTER_BID_PRICE,
        &[worst_order],
    )
    .succeeds();

    assert_eq!(
        test.read::<Order>(&worst_order).status,
        OrderStatus::Cancelled as u8
    );
    let user = test.read::<MarketUser>(&owner.market_user);
    assert_eq!(
        user.unsettled_quote,
        EVICTION_WORST_BID_PRICE * EVICTION_ORDER_QUANTITY * QUOTE_LOT_SIZE
    );
    // One order out, one order in.
    assert_eq!(user.open_orders_len as u64, ORDERS_PER_FILLER);
}

// --- Pause and resume: a pause stops new orders and nothing else ---

// The pause tests share one resting ask and one crossing bid. Chosen apart
// from the suite's other sizes so a balance that matches is this test's own.
const PAUSE_ASK_ID: u64 = 1;
const PAUSE_BID_ID: u64 = 2;
const PAUSE_PRICE: u64 = 1_300;
const PAUSE_QUANTITY: u64 = 7;
const PAUSE_GROSS: u64 = PAUSE_PRICE * PAUSE_QUANTITY * QUOTE_LOT_SIZE; // 9100
const PAUSE_FEE: u64 = 91; // ceil(9100 * 100 / 10000)
const PAUSE_LOCKED_BASE: u64 = PAUSE_QUANTITY * BASE_LOT_SIZE; // 700
const ASK: u8 = 1;

/// A market with the maker (the seller) and the taker (the buyer) registered
/// and funded for the pause tests' one ask and one bid.
fn init_pause_market(test: &mut Test) -> Address {
    let market = init_market(test);
    initialize_market_user(test, market, MAKER);
    initialize_market_user(test, market, TAKER);
    add_token_account(test, MAKER_BASE, BASE_MINT, MAKER, PAUSE_LOCKED_BASE);
    add_token_account(test, MAKER_QUOTE, QUOTE_MINT, MAKER, 0);
    add_token_account(test, TAKER_BASE, BASE_MINT, TAKER, 0);
    add_token_account(test, TAKER_QUOTE, QUOTE_MINT, TAKER, PAUSE_GROSS);
    market
}

/// The maker places the pause tests' ask.
fn place_pause_ask(test: &mut Test, market: Address) -> Outcome {
    place_order(
        test,
        market,
        MAKER,
        MAKER_BASE,
        MAKER_QUOTE,
        ASK,
        PAUSE_PRICE,
        PAUSE_QUANTITY,
        PAUSE_ASK_ID,
        &[],
    )
}

#[test]
fn pause_market_refuses_new_orders_with_market_paused() {
    let test = &mut new_test();
    let market = init_pause_market(test);

    pause_market(test, market, AUTHORITY).succeeds();
    assert!(!test.read::<Market>(&market).is_active);

    place_pause_ask(test, market).fails(OrderBookError::MarketPaused);
    // The refused ask locked nothing.
    let vaults = vaults(market);
    assert_eq!(test.tokens(vaults.base), 0);
    assert_eq!(test.tokens(MAKER_BASE), PAUSE_LOCKED_BASE);
}

#[test]
fn paused_market_still_cancels_and_settles_a_resting_order() {
    let test = &mut new_test();
    let market = init_pause_market(test);
    let vaults = vaults(market);

    place_pause_ask(test, market).succeeds();
    assert_eq!(test.tokens(vaults.base), PAUSE_LOCKED_BASE);

    pause_market(test, market, AUTHORITY).succeeds();

    // The ask was placed before the pause; its owner can still cancel it
    // and take the locked base back out while the market is paused. The
    // 0.2.0 harness runs one instruction at a time, so the cancel and the
    // settlement that shared a transaction run back to back.
    test.run(cancel_order_instruction(market, PAUSE_ASK_ID, MAKER))
        .succeeds();
    test.run(settle_funds_instruction(
        market,
        MAKER,
        MAKER_BASE,
        MAKER_QUOTE,
    ))
    .succeeds();

    let ask = order_address(&market, PAUSE_ASK_ID);
    assert_eq!(
        test.read::<Order>(&ask).status,
        OrderStatus::Cancelled as u8
    );
    assert_eq!(test.tokens(vaults.base), 0);
    assert_eq!(test.tokens(MAKER_BASE), PAUSE_LOCKED_BASE);
}

#[test]
fn paused_market_still_pays_out_fills_and_withdraws_fees() {
    let test = &mut new_test();
    let market = init_pause_market(test);
    let maker_market_user = market_user_address(&market, &MAKER);
    let vaults = vaults(market);
    add_token_account(test, AUTHORITY_QUOTE, QUOTE_MINT, AUTHORITY, 0);

    // A fill before the pause leaves the maker owed quote in their
    // unsettled balance and the fee vault holding the taker fee.
    place_pause_ask(test, market).succeeds();
    let ask = order_address(&market, PAUSE_ASK_ID);
    place_order(
        test,
        market,
        TAKER,
        TAKER_BASE,
        TAKER_QUOTE,
        BID,
        PAUSE_PRICE,
        PAUSE_QUANTITY,
        PAUSE_BID_ID,
        &[(ask, maker_market_user)],
    )
    .succeeds();
    assert_eq!(test.tokens(vaults.fee), PAUSE_FEE);

    pause_market(test, market, AUTHORITY).succeeds();

    // The maker's settlement goes through while paused.
    settle_funds(test, market, MAKER, MAKER_BASE, MAKER_QUOTE).succeeds();
    assert_eq!(test.tokens(MAKER_QUOTE), PAUSE_GROSS - PAUSE_FEE);

    // So does the authority's fee withdrawal.
    withdraw_fees(test, market, AUTHORITY_QUOTE, AUTHORITY).succeeds();
    assert_eq!(test.tokens(vaults.fee), 0);
    assert_eq!(test.tokens(AUTHORITY_QUOTE), PAUSE_FEE);
}

#[test]
fn resume_market_accepts_orders_again() {
    let test = &mut new_test();
    let market = init_pause_market(test);

    pause_market(test, market, AUTHORITY).succeeds();
    place_pause_ask(test, market).fails(OrderBookError::MarketPaused);

    resume_market(test, market, AUTHORITY).succeeds();
    assert!(test.read::<Market>(&market).is_active);

    // The same ask, refused a moment ago, now rests and locks its base.
    place_pause_ask(test, market).succeeds();
    let vaults = vaults(market);
    assert_eq!(test.tokens(vaults.base), PAUSE_LOCKED_BASE);
}

#[test]
fn only_the_market_authority_can_pause_or_resume() {
    let test = &mut new_test();
    let market = init_pause_market(test);

    // A trader signing `pause_market` is refused, and the market stays open:
    // the ask goes through afterwards.
    pause_market(test, market, TAKER).fails(OrderBookError::NotMarketAuthority);
    place_pause_ask(test, market).succeeds();

    // Once the authority has paused, a trader signing `resume_market` is
    // refused too, and the market stays paused: the taker's bid is refused.
    pause_market(test, market, AUTHORITY).succeeds();
    resume_market(test, market, TAKER).fails(OrderBookError::NotMarketAuthority);
    place_order(
        test,
        market,
        TAKER,
        TAKER_BASE,
        TAKER_QUOTE,
        BID,
        PAUSE_PRICE,
        PAUSE_QUANTITY,
        PAUSE_BID_ID,
        &[],
    )
    .fails(OrderBookError::MarketPaused);
}

// --- Closing accounts: a finished order and an idle MarketUser give their
// rent back to the owner who paid it. Every test here uses the maker's ask of
// CLOSE_QUANTITY lots at CLOSE_PRICE (order CLOSE_ASK_ID), and the ones that
// need a fill cross it with the taker's bid (order CLOSE_BID_ID). quasar-test
// charges no transaction fee, so an owner's balance rises by exactly the
// closed account's rent. ---

const CLOSE_ASK_ID: u64 = 1;
const CLOSE_BID_ID: u64 = 2;
const CLOSE_PRICE: u64 = 100;
const CLOSE_QUANTITY: u64 = 5;
const CLOSE_LOCKED_BASE: u64 = CLOSE_QUANTITY * BASE_LOT_SIZE; // 500
const CLOSE_GROSS: u64 = CLOSE_PRICE * CLOSE_QUANTITY * QUOTE_LOT_SIZE; // 500
const CLOSE_FEE: u64 = 5; // ceil(500 * 100 / 10000)

/// A market with the maker and taker registered and funded for the closing
/// tests' ask and the bid that crosses it.
fn init_close_market(test: &mut Test) -> Address {
    let market = init_market(test);
    initialize_market_user(test, market, MAKER);
    initialize_market_user(test, market, TAKER);
    add_token_account(test, MAKER_BASE, BASE_MINT, MAKER, CLOSE_LOCKED_BASE);
    add_token_account(test, MAKER_QUOTE, QUOTE_MINT, MAKER, 0);
    add_token_account(test, TAKER_BASE, BASE_MINT, TAKER, 0);
    add_token_account(test, TAKER_QUOTE, QUOTE_MINT, TAKER, CLOSE_GROSS);
    market
}

/// The maker rests the closing tests' ask.
fn place_close_ask(test: &mut Test, market: Address) {
    place_order(
        test,
        market,
        MAKER,
        MAKER_BASE,
        MAKER_QUOTE,
        ASK,
        CLOSE_PRICE,
        CLOSE_QUANTITY,
        CLOSE_ASK_ID,
        &[],
    )
    .succeeds();
}

/// The taker crosses the maker's ask with a bid of `quantity` lots at the
/// same price: the whole ask when `quantity` is CLOSE_QUANTITY, part of it
/// otherwise.
fn cross_close_ask(test: &mut Test, market: Address, quantity: u64) {
    let maker_order = order_address(&market, CLOSE_ASK_ID);
    let maker_market_user = market_user_address(&market, &MAKER);
    place_order(
        test,
        market,
        TAKER,
        TAKER_BASE,
        TAKER_QUOTE,
        BID,
        CLOSE_PRICE,
        quantity,
        CLOSE_BID_ID,
        &[(maker_order, maker_market_user)],
    )
    .succeeds();
}

/// The maker cancels their ask, which credits its locked base to their
/// unsettled balance.
fn cancel_close_ask(test: &mut Test, market: Address) {
    cancel_order(test, market, CLOSE_ASK_ID, MAKER).succeeds();
}

fn close_order(market: Address, owner: Address, order_id: u64) -> Instruction {
    quasar_order_book::close_order::instruction(
        (market, order_address(&market, order_id), owner),
        (),
    )
}

/// `close_market_user` signed by `owner` for the MarketUser of
/// `account_owner`: the signer's own, unless a test is checking that a
/// non-owner is refused.
fn close_market_user(market: Address, owner: Address, account_owner: Address) -> Instruction {
    quasar_order_book::close_market_user::instruction(
        (market, market_user_address(&market, &account_owner), owner),
        (),
    )
}

/// Closes `order_id` as `owner`, asserting the account is gone afterwards and
/// that the owner's balance rose by exactly its rent.
fn close_order_and_assert_rent_returned(
    test: &mut Test,
    market: Address,
    owner: Address,
    order_id: u64,
) {
    let order = order_address(&market, order_id);
    let rent = test.lamports(&order);
    let owner_before = test.lamports(&owner);
    test.run(close_order(market, owner, order_id)).succeeds();
    assert_closed(test, order);
    assert_eq!(test.lamports(&owner), owner_before + rent);
}

#[test]
fn close_order_returns_a_cancelled_orders_rent() {
    let test = &mut new_test();
    let market = init_close_market(test);
    place_close_ask(test, market);
    cancel_close_ask(test, market);

    close_order_and_assert_rent_returned(test, market, MAKER, CLOSE_ASK_ID);

    // Closing the order touches neither the refund it had already credited
    // nor the vault that still holds the tokens until settlement.
    let maker_market_user = market_user_address(&market, &MAKER);
    assert_eq!(
        test.read::<MarketUser>(&maker_market_user).unsettled_base,
        CLOSE_LOCKED_BASE
    );
    let base_vault = vaults(market).base;
    assert_eq!(test.tokens(base_vault), CLOSE_LOCKED_BASE);
}

#[test]
fn close_order_returns_a_filled_orders_rent() {
    let test = &mut new_test();
    let market = init_close_market(test);
    place_close_ask(test, market);
    cross_close_ask(test, market, CLOSE_QUANTITY);

    // Both the maker's ask and the taker's bid filled in full; each owner
    // closes their own.
    close_order_and_assert_rent_returned(test, market, MAKER, CLOSE_ASK_ID);
    close_order_and_assert_rent_returned(test, market, TAKER, CLOSE_BID_ID);

    // The fills' credits are untouched: they live on the MarketUser
    // accounts, not on the orders.
    let maker_market_user = market_user_address(&market, &MAKER);
    let taker_market_user = market_user_address(&market, &TAKER);
    assert_eq!(
        test.read::<MarketUser>(&maker_market_user).unsettled_quote,
        CLOSE_GROSS - CLOSE_FEE
    );
    assert_eq!(
        test.read::<MarketUser>(&taker_market_user).unsettled_base,
        CLOSE_LOCKED_BASE
    );
}

#[test]
fn close_order_refuses_a_resting_order() {
    let test = &mut new_test();
    let market = init_close_market(test);
    place_close_ask(test, market);

    test.run(close_order(market, MAKER, CLOSE_ASK_ID))
        .fails(OrderBookError::OrderNotClosable);
    let order = order_address(&market, CLOSE_ASK_ID);
    assert_eq!(test.read::<Order>(&order).status, OrderStatus::Open as u8);
}

#[test]
fn close_order_refuses_a_partially_filled_order() {
    let test = &mut new_test();
    let market = init_close_market(test);
    place_close_ask(test, market);
    cross_close_ask(test, market, CLOSE_QUANTITY - 1);

    let order = order_address(&market, CLOSE_ASK_ID);
    assert_eq!(
        test.read::<Order>(&order).status,
        OrderStatus::PartiallyFilled as u8
    );

    test.run(close_order(market, MAKER, CLOSE_ASK_ID))
        .fails(OrderBookError::OrderNotClosable);
    assert_eq!(
        test.read::<Order>(&order).status,
        OrderStatus::PartiallyFilled as u8
    );
}

#[test]
fn close_order_refuses_a_non_owner() {
    let test = &mut new_test();
    let market = init_close_market(test);
    place_close_ask(test, market);
    cancel_close_ask(test, market);

    // The order is closable, but only by the maker: the taker signing for
    // it would be paid the maker's rent.
    test.run(close_order(market, TAKER, CLOSE_ASK_ID))
        .fails(OrderBookError::Unauthorized);
    let order = order_address(&market, CLOSE_ASK_ID);
    assert_eq!(
        test.read::<Order>(&order).status,
        OrderStatus::Cancelled as u8
    );
}

#[test]
fn close_market_user_returns_rent_when_nothing_is_open_or_owed() {
    let test = &mut new_test();
    let market = init_close_market(test);

    // Place, cancel and settle, so the account has been through a full
    // cycle and is back to nothing open and nothing owed.
    place_close_ask(test, market);
    cancel_close_ask(test, market);
    settle_funds(test, market, MAKER, MAKER_BASE, MAKER_QUOTE).succeeds();
    let maker_market_user = market_user_address(&market, &MAKER);
    let state = test.read::<MarketUser>(&maker_market_user);
    assert_eq!(state.open_orders_len, 0);
    assert_eq!(state.unsettled_base, 0);
    assert_eq!(state.unsettled_quote, 0);

    let rent = test.lamports(&maker_market_user);
    let maker_before = test.lamports(&MAKER);
    let close_ix = close_market_user(market, MAKER, MAKER);
    test.run(close_ix).succeeds();
    assert_closed(test, maker_market_user);
    assert_eq!(test.lamports(&MAKER), maker_before + rent);

    // The maker can come back to the market: the PDA is free to create
    // again.
    run_initialize_market_user(test, market, MAKER).succeeds();
    assert_eq!(test.read::<MarketUser>(&maker_market_user).owner, MAKER);
}

#[test]
fn close_market_user_refuses_an_open_order() {
    let test = &mut new_test();
    let market = init_close_market(test);
    place_close_ask(test, market);

    let close_ix = close_market_user(market, MAKER, MAKER);
    test.run(close_ix)
        .fails(OrderBookError::MarketUserNotClosable);
    let maker_market_user = market_user_address(&market, &MAKER);
    assert_eq!(
        test.read::<MarketUser>(&maker_market_user).open_orders_len,
        1
    );
}

#[test]
fn close_market_user_refuses_an_unsettled_balance() {
    let test = &mut new_test();
    let market = init_close_market(test);

    // Cancelled but not settled: nothing is open, but the refund is still
    // owed through this account and would be lost with it.
    place_close_ask(test, market);
    cancel_close_ask(test, market);
    let maker_market_user = market_user_address(&market, &MAKER);
    assert_eq!(
        test.read::<MarketUser>(&maker_market_user).open_orders_len,
        0
    );

    let close_ix = close_market_user(market, MAKER, MAKER);
    test.run(close_ix)
        .fails(OrderBookError::MarketUserNotClosable);
    assert_eq!(
        test.read::<MarketUser>(&maker_market_user).unsettled_base,
        CLOSE_LOCKED_BASE
    );
}

#[test]
fn close_market_user_refuses_a_non_owner() {
    let test = &mut new_test();
    let market = init_close_market(test);

    // The maker's account is closable, but the taker signing for it would
    // be paid the maker's rent.
    let close_ix = close_market_user(market, TAKER, MAKER);
    test.run(close_ix).fails(OrderBookError::Unauthorized);
    let maker_market_user = market_user_address(&market, &MAKER);
    assert_eq!(test.read::<MarketUser>(&maker_market_user).owner, MAKER);
}

#[test]
fn evicted_order_and_its_owners_market_user_close_after_settling() {
    let test = &mut new_test();
    let market = init_market(test);
    let fillers = fill_bid_side(test, market);
    let newcomer = create_trader(test, market, 100);
    let evicted = &fillers[0];
    let worst_order = order_address(&market, WORST_BID_ORDER_ID);

    // A better bid evicts the worst one, which eviction stamps Cancelled and
    // refunds through its owner's unsettled balance.
    place_bid(
        test,
        market,
        &newcomer,
        ORDERS_PER_SIDE + 1,
        EVICTION_BETTER_BID_PRICE,
        &[worst_order, evicted.market_user],
    )
    .succeeds();
    assert_eq!(
        test.read::<Order>(&worst_order).status,
        OrderStatus::Cancelled as u8
    );

    // The evicted owner's other bids (IDs 2 through ORDERS_PER_FILLER) still
    // rest, so they cancel those to have nothing open, then settle every
    // refund to have nothing owed.
    for order_id in WORST_BID_ORDER_ID + 1..=ORDERS_PER_FILLER {
        cancel_order(test, market, order_id, evicted.owner).succeeds();
    }
    settle_funds(test, market, evicted.owner, evicted.base, evicted.quote).succeeds();
    let evicted_user = test.read::<MarketUser>(&evicted.market_user);
    assert_eq!(evicted_user.open_orders_len, 0);
    assert_eq!(evicted_user.unsettled_base, 0);
    assert_eq!(evicted_user.unsettled_quote, 0);

    // The evicted order closes to its owner, then the owner's MarketUser.
    close_order_and_assert_rent_returned(test, market, evicted.owner, WORST_BID_ORDER_ID);
    let user_rent = test.lamports(&evicted.market_user);
    let owner_before = test.lamports(&evicted.owner);
    let close_ix = close_market_user(market, evicted.owner, evicted.owner);
    test.run(close_ix).succeeds();
    assert_closed(test, evicted.market_user);
    assert_eq!(test.lamports(&evicted.owner), owner_before + user_rent);
}
