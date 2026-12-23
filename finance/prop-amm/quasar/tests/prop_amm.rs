//! quasar-test integration tests: initialize a market, stock inventory, swap
//! against the oracle-anchored quote, and exercise every guard rail (operator
//! gating, slippage, staleness, confidence, pause, inventory limits).

use {
    quasar_lang::{
        Address, ProgramError,
        client::{AccountMeta, Instruction},
        error::Error,
        sysvar::{Clock, LastRestartSlot, Rent, SysvarData},
        wrapper::ProgramId,
    },
    quasar_prop_amm::{
        ID, InitializeMarketArgs, InventoryArgs, SetQuoteArgs, SwapArgs,
        instructions::shared::error, state::Market,
    },
    quasar_spl::token::Token,
    quasar_test::{Outcome, Test},
    solana_program_option::COption,
    solana_program_pack::Pack,
    spl_token_interface::state::{Account as TokenAccount, AccountState, Mint},
};

// The base is NVDAx (tokenized NVIDIA stock), which has 8 decimals; the quote
// is USDC, which has 6. The program reads both from the mints, so nothing in
// the quote math assumes they match.
const NVDAX_DECIMALS: u8 = 8;
const ONE_NVDAX: u64 = 100_000_000;
const USDC_DECIMALS: u8 = 6;
const ONE_USDC: u64 = 1_000_000;

// The walkthrough trade: at $165 with a 10 bps spread the ask is $165.165 and
// the bid $164.835, so 5 NVDAx costs 825.825 USDC and sells for 824.175. Both
// are exact in USDC's six decimals because the ask and bid have only three
// decimal places of a dollar, and 5 is a whole number of NVDAx whatever the
// token's decimals.
const FIVE_NVDAX: u64 = 5 * ONE_NVDAX;
const FIVE_NVDAX_AT_THE_ASK: u64 = 825_825_000; // 825.825 USDC
const FIVE_NVDAX_AT_THE_BID: u64 = 824_175_000; // 824.175 USDC
// The oracle quotes prices with 8 decimals, so $165 is 165 * 10^8.
const ORACLE_SCALE: u32 = 8;
const SPREAD_BPS: u16 = 10;
const MAX_CONFIDENCE_BPS: u16 = 100;

const DIRECTION_BUY_BASE: u8 = 0;
const DIRECTION_SELL_BASE: u8 = 1;

// A fixed current slot well above the staleness bound, so tests can write
// feed accounts that are fresh (slot = SLOT) or stale (slot older than the
// 150-slot bound). The Clock sysvar ACCOUNT is overwritten directly: the
// runtime fills its sysvar cache from the accounts it is given before falling
// back to its defaults, so `Clock::get()` and the `Sysvar<Clock>` account
// both see it.
const SLOT: u64 = 1_000;

// A wallet's starting balance, 10 SOL.
const WALLET_LAMPORTS: u64 = 10_000_000_000;

const SYSTEM: Address = Address::new_from_array([0; 32]);
const SYSVAR_OWNER: Address =
    Address::from_str_const("Sysvar1111111111111111111111111111111111111");

// Deterministic addresses.
const OPERATOR: Address = Address::new_from_array([1; 32]);
const BASE_MINT: Address = Address::new_from_array([2; 32]);
const QUOTE_MINT: Address = Address::new_from_array([3; 32]);
const FEED: Address = Address::new_from_array([4; 32]);
const OPERATOR_BASE: Address = Address::new_from_array([5; 32]);
const OPERATOR_QUOTE: Address = Address::new_from_array([6; 32]);
const TRADER: Address = Address::new_from_array([7; 32]);
const TRADER_BASE: Address = Address::new_from_array([8; 32]);
const TRADER_QUOTE: Address = Address::new_from_array([9; 32]);
const MALLORY: Address = Address::new_from_array([10; 32]);
const MALLORY_BASE: Address = Address::new_from_array([11; 32]);
const MALLORY_QUOTE: Address = Address::new_from_array([12; 32]);
// A program that is not the one the market recorded as its feed's owner.
const OTHER_PROGRAM: Address = Address::new_from_array([13; 32]);

/// The program and classic SPL Token. The System Program and the Clock and
/// Rent sysvars are always there.
fn new_test() -> Test {
    let mut test = Test::new(ID, "quasar_prop_amm");
    test.add_elf(Token::ID, Test::spl_token_elf());
    test
}

/// Reads of the harness's accounts that the tests share.
trait World {
    /// Whether an account holds lamports or data. A closed account, or one
    /// no instruction created, is an empty system account here.
    fn exists(&self, key: Address) -> bool;
    /// A token account's balance.
    fn tokens(&self, key: Address) -> u64;
}

impl World for Test {
    fn exists(&self, key: Address) -> bool {
        self.state()
            .iter()
            .any(|(known, _, lamports, data)| *known == key && (*lamports > 0 || !data.is_empty()))
    }

    fn tokens(&self, key: Address) -> u64 {
        TokenAccount::unpack(self.data(&key))
            .unwrap_or_else(|error| panic!("{key} is not a token account: {error}"))
            .amount
    }
}

/// Assertions on the accounts a successful instruction left behind.
struct Expect<'a>(&'a Test);

fn expect(test: &Test) -> Expect<'_> {
    Expect(test)
}

impl Expect<'_> {
    fn has_tokens(&self, key: Address, expected: u64) -> &Self {
        assert_eq!(
            self.0.tokens(key),
            expected,
            "unexpected token balance for {key}"
        );
        self
    }

    fn has_lamports(&self, key: Address, expected: u64) -> &Self {
        assert_eq!(
            self.0.lamports(&key),
            expected,
            "unexpected lamport balance for {key}"
        );
        self
    }

    /// Solana's closed-account state: no lamports, no data, owned by the
    /// System Program.
    fn is_closed(&self, key: Address) -> &Self {
        assert_eq!(
            self.0.lamports(&key),
            0,
            "closed account still holds lamports"
        );
        assert!(
            self.0.data(&key).is_empty(),
            "closed account still holds data"
        );
        assert_eq!(
            self.0.owner(&key),
            SYSTEM,
            "closed account is not system-owned"
        );
        self
    }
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

fn add_mint(test: &mut Test, key: Address, decimals: u8) {
    let mut data = vec![0; Mint::LEN];
    Mint {
        mint_authority: COption::Some(OPERATOR),
        supply: 0,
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

fn dollars(whole: i128) -> i128 {
    whole * 10i128.pow(ORACLE_SCALE)
}

/// Pin the Clock sysvar account at `SLOT`. Clock's layout is the raw
/// little-endian fields: slot, epoch_start_timestamp, epoch,
/// leader_schedule_epoch, unix_timestamp.
fn set_clock(test: &mut Test) {
    let mut data = Vec::with_capacity(40);
    data.extend_from_slice(&SLOT.to_le_bytes());
    data.extend_from_slice(&0i64.to_le_bytes());
    data.extend_from_slice(&0u64.to_le_bytes());
    data.extend_from_slice(&0u64.to_le_bytes());
    data.extend_from_slice(&0i64.to_le_bytes());
    test.set(Clock::ID, SYSVAR_OWNER, 1_169_280, data);
}

/// A feed account in this program's layout: price (i128), scale (u32),
/// last_update_slot (u64), confidence (u64), owned by the system program,
/// which the market therefore records as the feed's owning program. The tests
/// own this; production reads a real feed.
fn set_feed_at_slot(test: &mut Test, price: i128, slot: u64, confidence: u64) {
    set_feed_owned_by(test, SYSTEM, price, slot, confidence);
}

/// Write the feed account at `FEED` with `owner` as its owning program. The
/// bytes are the same whoever owns it, so a copy owned by another program
/// still decodes as a fresh, confident price at the pinned scale.
fn set_feed_owned_by(test: &mut Test, owner: Address, price: i128, slot: u64, confidence: u64) {
    let mut data = Vec::with_capacity(36);
    data.extend_from_slice(&price.to_le_bytes());
    data.extend_from_slice(&ORACLE_SCALE.to_le_bytes());
    data.extend_from_slice(&slot.to_le_bytes());
    data.extend_from_slice(&confidence.to_le_bytes());
    test.set(FEED, owner, 1_000_000, data);
}

fn set_feed(test: &mut Test, price: i128, confidence: u64) {
    set_feed_at_slot(test, price, SLOT, confidence);
}

/// Write the feed with an update slot older than the 150-slot staleness bound
/// (the Clock sysvar sits at `SLOT`).
fn make_price_stale(test: &mut Test) {
    set_feed_at_slot(test, dollars(165), SLOT - 151, 0);
}

/// Pin the LastRestartSlot sysvar account, simulating a cluster restart at
/// `slot`: prices stamped at or before it must be rejected until the
/// publisher posts again. The sysvar's whole data is one little-endian u64.
fn set_last_restart_slot(test: &mut Test, slot: u64) {
    test.set(
        LastRestartSlot::ID,
        SYSVAR_OWNER,
        1_169_280,
        slot.to_le_bytes().to_vec(),
    );
}

// The number the operator picks when creating the market. It is a seed of
// the market's address.
const MARKET_ID: u64 = 0;

/// The address of the market `operator` creates for the NVDAx/USDC pair with
/// `market_id`.
fn market_address_of(operator: Address, market_id: u64) -> Address {
    Address::find_program_address(
        &[
            b"market",
            BASE_MINT.as_ref(),
            QUOTE_MINT.as_ref(),
            operator.as_ref(),
            &market_id.to_le_bytes(),
        ],
        &ID,
    )
    .0
}

/// The market most tests use: the one `OPERATOR` creates with `MARKET_ID`.
fn market_address() -> Address {
    market_address_of(OPERATOR, MARKET_ID)
}

fn env_of(market: Address) -> Env {
    Env {
        market,
        base_vault: Address::find_program_address(&[b"base_vault", market.as_ref()], &ID).0,
        quote_vault: Address::find_program_address(&[b"quote_vault", market.as_ref()], &ID).0,
    }
}

fn init_market(test: &mut Test, spread_bps: u16) -> Outcome {
    init_market_as(test, OPERATOR, MARKET_ID, spread_bps)
}

/// `operator` creates a market for the NVDAx/USDC pair with `market_id`.
fn init_market_as(test: &mut Test, operator: Address, market_id: u64, spread_bps: u16) -> Outcome {
    let env = env_of(market_address_of(operator, market_id));
    for key in [env.market, env.base_vault, env.quote_vault] {
        add_empty(test, key);
    }
    let accounts = (
        operator,
        env.market,
        BASE_MINT,
        QUOTE_MINT,
        FEED,
        env.base_vault,
        env.quote_vault,
        Token::ID,
        SYSTEM,
        Rent::ID,
    );
    test.run(quasar_prop_amm::initialize_market::instruction(
        accounts,
        InitializeMarketArgs {
            market_id,
            oracle_scale: ORACLE_SCALE,
            spread_bps,
            max_confidence_bps: MAX_CONFIDENCE_BPS,
        },
    ))
}

struct Env {
    market: Address,
    base_vault: Address,
    quote_vault: Address,
}

/// Mints, feed at $165, clock at `SLOT`, funded operator inventory accounts,
/// and an initialized (but unstocked) market at `spread_bps`.
fn base_world(test: &mut Test, spread_bps: u16) -> (Env, Outcome) {
    add_wallet(test, OPERATOR);
    add_mint(test, BASE_MINT, NVDAX_DECIMALS);
    add_mint(test, QUOTE_MINT, USDC_DECIMALS);
    set_feed(test, dollars(165), 0);
    set_clock(test);
    add_token_account(test, OPERATOR_BASE, BASE_MINT, OPERATOR, 10_000 * ONE_NVDAX);
    add_token_account(
        test,
        OPERATOR_QUOTE,
        QUOTE_MINT,
        OPERATOR,
        10_000_000 * ONE_USDC,
    );
    let outcome = init_market(test, spread_bps);
    (env_of(market_address()), outcome)
}

fn deposit_inventory(
    test: &mut Test,
    env: &Env,
    signer: Address,
    signer_base: Address,
    signer_quote: Address,
    base: u64,
    quote: u64,
) -> Outcome {
    let accounts = (
        signer,
        env.market,
        BASE_MINT,
        QUOTE_MINT,
        env.base_vault,
        env.quote_vault,
        signer_base,
        signer_quote,
        Token::ID,
    );
    test.run(quasar_prop_amm::deposit_inventory::instruction(
        accounts,
        InventoryArgs {
            base_amount: base,
            quote_amount: quote,
        },
    ))
}

/// Market with a 10 bps spread and 1,000 NVDAx + 200,000 USDC of operator
/// inventory deposited.
fn setup(test: &mut Test) -> Env {
    let (env, outcome) = base_world(test, SPREAD_BPS);
    outcome.succeeds();
    deposit_inventory(
        test,
        &env,
        OPERATOR,
        OPERATOR_BASE,
        OPERATOR_QUOTE,
        1_000 * ONE_NVDAX,
        200_000 * ONE_USDC,
    )
    .succeeds();
    env
}

fn fund_trader(
    test: &mut Test,
    wallet: Address,
    base_account: Address,
    quote_account: Address,
    base: u64,
    quote: u64,
) {
    add_wallet(test, wallet);
    add_token_account(test, base_account, BASE_MINT, wallet, base);
    add_token_account(test, quote_account, QUOTE_MINT, wallet, quote);
}

fn set_quote(test: &mut Test, signer: Address, spread_bps: u16, paused: u8) -> Outcome {
    set_quote_on(test, market_address(), signer, spread_bps, paused)
}

fn set_quote_on(
    test: &mut Test,
    market: Address,
    signer: Address,
    spread_bps: u16,
    paused: u8,
) -> Outcome {
    let accounts = (signer, market, BASE_MINT, QUOTE_MINT);
    test.run(quasar_prop_amm::set_quote::instruction(
        accounts,
        SetQuoteArgs { spread_bps, paused },
    ))
}

#[allow(clippy::too_many_arguments)]
fn swap(
    test: &mut Test,
    env: &Env,
    trader: Address,
    trader_base: Address,
    trader_quote: Address,
    direction: u8,
    amount_in: u64,
    minimum_amount_out: u64,
) -> Outcome {
    let accounts = (
        trader,
        env.market,
        FEED,
        BASE_MINT,
        QUOTE_MINT,
        env.base_vault,
        env.quote_vault,
        trader_base,
        trader_quote,
        Token::ID,
        Clock::ID,
    );
    test.run(quasar_prop_amm::swap::instruction(
        accounts,
        SwapArgs {
            direction,
            amount_in,
            minimum_amount_out,
        },
    ))
}

fn withdraw_inventory(
    test: &mut Test,
    env: &Env,
    signer: Address,
    signer_base: Address,
    signer_quote: Address,
    base: u64,
    quote: u64,
) -> Outcome {
    let accounts = (
        signer,
        env.market,
        BASE_MINT,
        QUOTE_MINT,
        env.base_vault,
        env.quote_vault,
        signer_base,
        signer_quote,
        Token::ID,
    );
    test.run(quasar_prop_amm::withdraw_inventory::instruction(
        accounts,
        InventoryArgs {
            base_amount: base,
            quote_amount: quote,
        },
    ))
}

fn close_market(test: &mut Test, env: &Env, signer: Address) -> Outcome {
    let accounts = (
        signer,
        env.market,
        BASE_MINT,
        QUOTE_MINT,
        env.base_vault,
        env.quote_vault,
        Token::ID,
    );
    test.run(quasar_prop_amm::close_market::instruction(accounts, ()))
}

/// A plain SPL Token `transfer_checked` (instruction 12) of `amount` minor
/// units from `from_account` (owned by `sender`) straight into `vault`.
/// Nothing in the market program runs: this is a third party donating tokens
/// to a vault, not the operator's `deposit_inventory`.
fn donate_to_vault(
    test: &mut Test,
    sender: Address,
    from_account: Address,
    mint: Address,
    decimals: u8,
    vault: Address,
    amount: u64,
) {
    let before = test.tokens(vault);
    let mut data = vec![12u8];
    data.extend_from_slice(&amount.to_le_bytes());
    data.push(decimals);
    test.run(Instruction {
        program_id: Token::ID,
        accounts: vec![
            AccountMeta::new(from_account, false),
            AccountMeta::new_readonly(mint, false),
            AccountMeta::new(vault, false),
            AccountMeta::new_readonly(sender, true),
        ],
        data,
    })
    .succeeds();
    expect(test).has_tokens(vault, before + amount);
}

/// Write raw bytes as the feed account, owned by the program the market
/// recorded, so only the layout and value checks can refuse it.
fn set_feed_data(test: &mut Test, data: Vec<u8>) {
    test.set(FEED, SYSTEM, 1_000_000, data);
}

#[test]
fn initialize_market_creates_market_and_stocked_vaults() {
    let test = &mut new_test();
    let env = setup(test);
    // The market and both vaults were created, and the inventory landed.
    assert!(test.exists(env.market));
    assert_eq!(test.tokens(env.base_vault), 1_000 * ONE_NVDAX);
    assert_eq!(test.tokens(env.quote_vault), 200_000 * ONE_USDC);
    // The market account itself is the token authority of both vaults (the
    // owner field is bytes 32..64 of the SPL Token account layout).
    let vault_owner = |address: Address| Address::try_from(&test.data(&address)[32..64]).unwrap();
    assert_eq!(vault_owner(env.base_vault), env.market);
    assert_eq!(vault_owner(env.quote_vault), env.market);
}

/// Alice buys 5 NVDAx. At $165 with a 10 bps spread the ask is $165.165, so
/// 5 NVDAx costs exactly 825.825 USDC.
#[test]
fn swap_buys_base_at_the_ask() {
    let test = &mut new_test();
    let env = setup(test);
    let quote_in = FIVE_NVDAX_AT_THE_ASK;
    fund_trader(test, TRADER, TRADER_BASE, TRADER_QUOTE, 0, quote_in);

    swap(
        test,
        &env,
        TRADER,
        TRADER_BASE,
        TRADER_QUOTE,
        DIRECTION_BUY_BASE,
        quote_in,
        FIVE_NVDAX,
    )
    .succeeds();
    expect(test)
        .has_tokens(TRADER_BASE, FIVE_NVDAX)
        .has_tokens(TRADER_QUOTE, 0)
        // Conservation: the vaults moved by exactly the two legs of the fill.
        .has_tokens(env.base_vault, 995 * ONE_NVDAX)
        .has_tokens(env.quote_vault, 200_000 * ONE_USDC + quote_in);
}

/// Bob sells 5 NVDAx. At $165 with a 10 bps spread the bid is $164.835, so
/// he receives exactly 824.175 USDC.
#[test]
fn swap_sells_base_at_the_bid() {
    let test = &mut new_test();
    let env = setup(test);
    fund_trader(test, TRADER, TRADER_BASE, TRADER_QUOTE, FIVE_NVDAX, 0);

    swap(
        test,
        &env,
        TRADER,
        TRADER_BASE,
        TRADER_QUOTE,
        DIRECTION_SELL_BASE,
        FIVE_NVDAX,
        FIVE_NVDAX_AT_THE_BID,
    )
    .succeeds();
    expect(test)
        .has_tokens(TRADER_BASE, 0)
        .has_tokens(TRADER_QUOTE, FIVE_NVDAX_AT_THE_BID)
        .has_tokens(env.base_vault, 1_005 * ONE_NVDAX)
        .has_tokens(env.quote_vault, 200_000 * ONE_USDC - FIVE_NVDAX_AT_THE_BID);
}

/// A buy immediately followed by a sell of the same 5 NVDAx costs exactly
/// the round-trip spread: 1.65 USDC, all of which stays in the inventory.
#[test]
fn round_trip_costs_exactly_the_spread() {
    let test = &mut new_test();
    let env = setup(test);
    let quote_in = FIVE_NVDAX_AT_THE_ASK;
    fund_trader(test, TRADER, TRADER_BASE, TRADER_QUOTE, 0, quote_in);

    swap(
        test,
        &env,
        TRADER,
        TRADER_BASE,
        TRADER_QUOTE,
        DIRECTION_BUY_BASE,
        quote_in,
        0,
    )
    .succeeds();
    swap(
        test,
        &env,
        TRADER,
        TRADER_BASE,
        TRADER_QUOTE,
        DIRECTION_SELL_BASE,
        FIVE_NVDAX,
        0,
    )
    .succeeds();
    expect(test)
        .has_tokens(TRADER_BASE, 0)
        // 825.825 in, 824.175 back: the market kept 1.65 USDC.
        .has_tokens(TRADER_QUOTE, quote_in - 1_650_000)
        .has_tokens(env.base_vault, 1_000 * ONE_NVDAX)
        .has_tokens(env.quote_vault, 200_000 * ONE_USDC + 1_650_000);
}

/// When the oracle reprices, the quote follows instantly. At $170 the ask is
/// $170.17, so 5 NVDAx costs exactly 850.85 USDC.
#[test]
fn quote_follows_the_oracle() {
    let test = &mut new_test();
    let env = setup(test);
    set_feed(test, dollars(170), 0);

    let quote_in = 850_850_000;
    fund_trader(test, TRADER, TRADER_BASE, TRADER_QUOTE, 0, quote_in);
    swap(
        test,
        &env,
        TRADER,
        TRADER_BASE,
        TRADER_QUOTE,
        DIRECTION_BUY_BASE,
        quote_in,
        FIVE_NVDAX,
    )
    .succeeds();
    expect(test).has_tokens(TRADER_BASE, FIVE_NVDAX);
}

/// The operator re-quotes to a 50 bps spread; the next fill prices at
/// $165.825, so 5 NVDAx costs exactly 829.125 USDC.
#[test]
fn set_quote_changes_the_spread() {
    let test = &mut new_test();
    let env = setup(test);
    set_quote(test, OPERATOR, 50, 0).succeeds();

    let quote_in = 829_125_000;
    fund_trader(test, TRADER, TRADER_BASE, TRADER_QUOTE, 0, quote_in);
    swap(
        test,
        &env,
        TRADER,
        TRADER_BASE,
        TRADER_QUOTE,
        DIRECTION_BUY_BASE,
        quote_in,
        FIVE_NVDAX,
    )
    .succeeds();
    expect(test).has_tokens(TRADER_BASE, FIVE_NVDAX);
}

/// The operator can withdraw every token in both vaults at any time — its
/// capital, its exit. Afterwards swaps fail rather than misprice.
#[test]
fn operator_can_withdraw_everything_and_swaps_then_fail() {
    let test = &mut new_test();
    let env = setup(test);
    withdraw_inventory(
        test,
        &env,
        OPERATOR,
        OPERATOR_BASE,
        OPERATOR_QUOTE,
        1_000 * ONE_NVDAX,
        200_000 * ONE_USDC,
    )
    .succeeds();
    expect(test)
        .has_tokens(env.base_vault, 0)
        .has_tokens(env.quote_vault, 0)
        .has_tokens(OPERATOR_BASE, 10_000 * ONE_NVDAX)
        .has_tokens(OPERATOR_QUOTE, 10_000_000 * ONE_USDC);

    fund_trader(
        test,
        TRADER,
        TRADER_BASE,
        TRADER_QUOTE,
        0,
        FIVE_NVDAX_AT_THE_ASK,
    );
    swap(
        test,
        &env,
        TRADER,
        TRADER_BASE,
        TRADER_QUOTE,
        DIRECTION_BUY_BASE,
        FIVE_NVDAX_AT_THE_ASK,
        0,
    )
    .fails(ProgramError::Custom(error::INSUFFICIENT_INVENTORY));
}

/// Maria withdraws every token, then closes the market. The market account
/// and both vaults are gone, and the three rents she paid at
/// `initialize_market` come back to her to the lamport.
#[test]
fn close_market_returns_all_three_rents() {
    let test = &mut new_test();
    let env = setup(test);
    withdraw_inventory(
        test,
        &env,
        OPERATOR,
        OPERATOR_BASE,
        OPERATOR_QUOTE,
        1_000 * ONE_NVDAX,
        200_000 * ONE_USDC,
    )
    .succeeds();

    let operator_before = test.lamports(&OPERATOR);
    let rents = test.lamports(&env.market)
        + test.lamports(&env.base_vault)
        + test.lamports(&env.quote_vault);
    assert!(rents > 0);

    close_market(test, &env, OPERATOR).succeeds();
    expect(test)
        .is_closed(env.market)
        .is_closed(env.base_vault)
        .is_closed(env.quote_vault)
        .has_lamports(OPERATOR, operator_before + rents);
    // The inventory went back through `withdraw_inventory`, so the operator
    // holds every token it started with.
    assert_eq!(test.tokens(OPERATOR_BASE), 10_000 * ONE_NVDAX);
    assert_eq!(test.tokens(OPERATOR_QUOTE), 10_000_000 * ONE_USDC);
}

/// The market cannot close while either vault holds a single minor unit: the
/// operator withdraws first. Each vault's check is exercised on its own.
#[test]
fn close_market_refuses_while_a_vault_holds_tokens() {
    let test = &mut new_test();
    let env = setup(test);
    close_market(test, &env, OPERATOR).fails(ProgramError::Custom(error::INVENTORY_NOT_EMPTY));

    // Base vault empty, quote vault still stocked.
    withdraw_inventory(
        test,
        &env,
        OPERATOR,
        OPERATOR_BASE,
        OPERATOR_QUOTE,
        1_000 * ONE_NVDAX,
        0,
    )
    .succeeds();
    close_market(test, &env, OPERATOR).fails(ProgramError::Custom(error::INVENTORY_NOT_EMPTY));

    // Quote vault empty, one minor unit of base back in the base vault.
    withdraw_inventory(
        test,
        &env,
        OPERATOR,
        OPERATOR_BASE,
        OPERATOR_QUOTE,
        0,
        200_000 * ONE_USDC,
    )
    .succeeds();
    deposit_inventory(test, &env, OPERATOR, OPERATOR_BASE, OPERATOR_QUOTE, 1, 0).succeeds();
    close_market(test, &env, OPERATOR).fails(ProgramError::Custom(error::INVENTORY_NOT_EMPTY));
    assert!(test.exists(env.market));

    withdraw_inventory(test, &env, OPERATOR, OPERATOR_BASE, OPERATOR_QUOTE, 1, 0).succeeds();
    close_market(test, &env, OPERATOR).succeeds();
    expect(test).is_closed(env.market);
}

/// Nobody can wedge the close or slip tokens past it by sending them straight
/// to a vault. After Maria withdraws everything, a stranger sends one minor
/// unit of NVDAx into the base vault with a plain token transfer, not
/// `deposit_inventory`, and the close is refused; then one minor unit of USDC
/// into the quote vault, and the close is refused again. Maria withdraws each
/// donation like any other inventory and the market closes.
#[test]
fn close_market_refuses_tokens_sent_straight_to_a_vault() {
    let test = &mut new_test();
    let env = setup(test);
    withdraw_inventory(
        test,
        &env,
        OPERATOR,
        OPERATOR_BASE,
        OPERATOR_QUOTE,
        1_000 * ONE_NVDAX,
        200_000 * ONE_USDC,
    )
    .succeeds();
    fund_trader(test, MALLORY, MALLORY_BASE, MALLORY_QUOTE, 1, 1);

    donate_to_vault(
        test,
        MALLORY,
        MALLORY_BASE,
        BASE_MINT,
        NVDAX_DECIMALS,
        env.base_vault,
        1,
    );
    close_market(test, &env, OPERATOR).fails(ProgramError::Custom(error::INVENTORY_NOT_EMPTY));
    assert!(test.exists(env.market));
    withdraw_inventory(test, &env, OPERATOR, OPERATOR_BASE, OPERATOR_QUOTE, 1, 0).succeeds();

    donate_to_vault(
        test,
        MALLORY,
        MALLORY_QUOTE,
        QUOTE_MINT,
        USDC_DECIMALS,
        env.quote_vault,
        1,
    );
    close_market(test, &env, OPERATOR).fails(ProgramError::Custom(error::INVENTORY_NOT_EMPTY));
    assert!(test.exists(env.market));
    withdraw_inventory(test, &env, OPERATOR, OPERATOR_BASE, OPERATOR_QUOTE, 0, 1).succeeds();

    close_market(test, &env, OPERATOR).succeeds();
    expect(test).is_closed(env.market);
    // The operator now holds its own inventory plus both donated units.
    assert_eq!(test.tokens(OPERATOR_BASE), 10_000 * ONE_NVDAX + 1);
    assert_eq!(test.tokens(OPERATOR_QUOTE), 10_000_000 * ONE_USDC + 1);
}

/// A closed market cannot fill. Its account is gone, so a swap naming it
/// fails before any token moves, and the trader keeps every token.
#[test]
fn swap_against_a_closed_market_fails() {
    let test = &mut new_test();
    let env = setup(test);
    withdraw_inventory(
        test,
        &env,
        OPERATOR,
        OPERATOR_BASE,
        OPERATOR_QUOTE,
        1_000 * ONE_NVDAX,
        200_000 * ONE_USDC,
    )
    .succeeds();
    close_market(test, &env, OPERATOR).succeeds();
    expect(test).is_closed(env.market);

    fund_trader(
        test,
        TRADER,
        TRADER_BASE,
        TRADER_QUOTE,
        0,
        FIVE_NVDAX_AT_THE_ASK,
    );
    // The closed market's address is an empty system account. Quasar checks
    // an account's data length before its owner, so loading it as a `Market`
    // fails with `Error::DataLength` before the handler runs.
    swap(
        test,
        &env,
        TRADER,
        TRADER_BASE,
        TRADER_QUOTE,
        DIRECTION_BUY_BASE,
        FIVE_NVDAX_AT_THE_ASK,
        0,
    )
    .fails(Error::DataLength);
    assert_eq!(test.tokens(TRADER_BASE), 0);
    assert_eq!(test.tokens(TRADER_QUOTE), FIVE_NVDAX_AT_THE_ASK);
}

#[test]
fn close_market_rejects_non_operator() {
    let test = &mut new_test();
    let env = setup(test);
    withdraw_inventory(
        test,
        &env,
        OPERATOR,
        OPERATOR_BASE,
        OPERATOR_QUOTE,
        1_000 * ONE_NVDAX,
        200_000 * ONE_USDC,
    )
    .succeeds();
    add_wallet(test, MALLORY);
    close_market(test, &env, MALLORY).fails(Error::HasOne);
    assert!(test.exists(env.market));
}

#[test]
fn withdraw_more_than_inventory_fails() {
    let test = &mut new_test();
    let env = setup(test);
    withdraw_inventory(
        test,
        &env,
        OPERATOR,
        OPERATOR_BASE,
        OPERATOR_QUOTE,
        1_001 * ONE_NVDAX,
        0,
    )
    .fails(ProgramError::Custom(error::INSUFFICIENT_INVENTORY));
}

/// `has_one(operator)` on the market is the whole access control, so an
/// imposter is refused by Quasar's constraint check before the handler runs.
#[test]
fn deposit_rejects_non_operator() {
    let test = &mut new_test();
    let env = setup(test);
    fund_trader(
        test,
        MALLORY,
        MALLORY_BASE,
        MALLORY_QUOTE,
        ONE_NVDAX,
        ONE_USDC,
    );
    deposit_inventory(
        test,
        &env,
        MALLORY,
        MALLORY_BASE,
        MALLORY_QUOTE,
        ONE_NVDAX,
        0,
    )
    .fails(Error::HasOne);
}

#[test]
fn withdraw_rejects_non_operator() {
    let test = &mut new_test();
    let env = setup(test);
    fund_trader(test, MALLORY, MALLORY_BASE, MALLORY_QUOTE, 0, 0);
    withdraw_inventory(
        test,
        &env,
        MALLORY,
        MALLORY_BASE,
        MALLORY_QUOTE,
        ONE_NVDAX,
        0,
    )
    .fails(Error::HasOne);
}

#[test]
fn set_quote_rejects_non_operator() {
    let test = &mut new_test();
    setup(test);
    add_wallet(test, MALLORY);
    set_quote(test, MALLORY, 500, 1).fails(Error::HasOne);
}

/// A fill below the caller's minimum is rejected, not filled worse.
#[test]
fn swap_rejects_slippage() {
    let test = &mut new_test();
    let env = setup(test);
    let quote_in = FIVE_NVDAX_AT_THE_ASK;
    fund_trader(test, TRADER, TRADER_BASE, TRADER_QUOTE, 0, quote_in);
    // The fill would be exactly 5 NVDAx; demand one minor unit more.
    swap(
        test,
        &env,
        TRADER,
        TRADER_BASE,
        TRADER_QUOTE,
        DIRECTION_BUY_BASE,
        quote_in,
        FIVE_NVDAX + 1,
    )
    .fails(ProgramError::Custom(error::SLIPPAGE_EXCEEDED));
}

/// An oracle price older than the staleness bound cannot be traded against:
/// a lagging quote is a free option for arbitrageurs.
#[test]
fn swap_rejects_stale_price() {
    let test = &mut new_test();
    let env = setup(test);
    make_price_stale(test);
    fund_trader(
        test,
        TRADER,
        TRADER_BASE,
        TRADER_QUOTE,
        0,
        FIVE_NVDAX_AT_THE_ASK,
    );
    swap(
        test,
        &env,
        TRADER,
        TRADER_BASE,
        TRADER_QUOTE,
        DIRECTION_BUY_BASE,
        FIVE_NVDAX_AT_THE_ASK,
        0,
    )
    .fails(ProgramError::Custom(error::STALE_PRICE));
}

/// A cluster restart passes hours of wall-clock time in zero slots, so a
/// price published before the halt can still look fresh by slot count. The
/// market must refuse to quote against it until the publisher posts again.
#[test]
fn swap_rejects_price_from_before_a_restart() {
    let test = &mut new_test();
    let env = setup(test);
    fund_trader(
        test,
        TRADER,
        TRADER_BASE,
        TRADER_QUOTE,
        0,
        FIVE_NVDAX_AT_THE_ASK * 2,
    );

    // The feed is stamped at `SLOT - 5`: fresh by the 150-slot staleness
    // bound, but published before a restart at `SLOT - 3`, so only the
    // restart check can catch it.
    set_feed_at_slot(test, dollars(165), SLOT - 5, 0);
    set_last_restart_slot(test, SLOT - 3);
    swap(
        test,
        &env,
        TRADER,
        TRADER_BASE,
        TRADER_QUOTE,
        DIRECTION_BUY_BASE,
        FIVE_NVDAX_AT_THE_ASK,
        0,
    )
    .fails(ProgramError::Custom(error::PRICE_PREDATES_RESTART));

    // Publishing after the restart (at `SLOT`) reopens the market.
    set_feed(test, dollars(165), 0);
    swap(
        test,
        &env,
        TRADER,
        TRADER_BASE,
        TRADER_QUOTE,
        DIRECTION_BUY_BASE,
        FIVE_NVDAX_AT_THE_ASK,
        0,
    )
    .succeeds();
}

/// The market records the program that owns its feed at creation and refuses
/// a price from a feed account owned by any other program, however well its
/// bytes decode. The feed is swapped for a byte-identical copy owned by an
/// unrelated program, and the refusal is by the owner alone: the same bytes
/// owned by the recorded program again are accepted.
#[test]
fn swap_rejects_price_feed_from_another_program() {
    let test = &mut new_test();
    let env = setup(test);
    assert_eq!(test.read::<Market>(&env.market).price_feed_program, SYSTEM);
    fund_trader(
        test,
        TRADER,
        TRADER_BASE,
        TRADER_QUOTE,
        0,
        FIVE_NVDAX_AT_THE_ASK,
    );

    set_feed_owned_by(test, OTHER_PROGRAM, dollars(165), SLOT, 0);
    swap(
        test,
        &env,
        TRADER,
        TRADER_BASE,
        TRADER_QUOTE,
        DIRECTION_BUY_BASE,
        FIVE_NVDAX_AT_THE_ASK,
        0,
    )
    .fails(ProgramError::Custom(error::PRICE_FEED_NOT_FROM_ORACLE));

    set_feed(test, dollars(165), 0);
    swap(
        test,
        &env,
        TRADER,
        TRADER_BASE,
        TRADER_QUOTE,
        DIRECTION_BUY_BASE,
        FIVE_NVDAX_AT_THE_ASK,
        0,
    )
    .succeeds();
}

/// A price the oracle itself is unsure about is rejected: the confidence band
/// (about 1.2% here) exceeds the market's 1% limit.
#[test]
fn swap_rejects_wide_confidence() {
    let test = &mut new_test();
    let env = setup(test);
    set_feed(test, dollars(165), 200_000_000);
    fund_trader(
        test,
        TRADER,
        TRADER_BASE,
        TRADER_QUOTE,
        0,
        FIVE_NVDAX_AT_THE_ASK,
    );
    swap(
        test,
        &env,
        TRADER,
        TRADER_BASE,
        TRADER_QUOTE,
        DIRECTION_BUY_BASE,
        FIVE_NVDAX_AT_THE_ASK,
        0,
    )
    .fails(ProgramError::Custom(error::ORACLE_CONFIDENCE_TOO_WIDE));
}

/// A zero or negative oracle price is not a price. The market refuses to
/// quote against either rather than divide by it or flip the spread.
#[test]
fn swap_rejects_non_positive_price() {
    let test = &mut new_test();
    let env = setup(test);
    fund_trader(
        test,
        TRADER,
        TRADER_BASE,
        TRADER_QUOTE,
        0,
        FIVE_NVDAX_AT_THE_ASK,
    );
    for price in [0, -dollars(165)] {
        set_feed(test, price, 0);
        swap(
            test,
            &env,
            TRADER,
            TRADER_BASE,
            TRADER_QUOTE,
            DIRECTION_BUY_BASE,
            FIVE_NVDAX_AT_THE_ASK,
            0,
        )
        .fails(ProgramError::Custom(error::NON_POSITIVE_PRICE));
    }
}

/// A market pinned to a feed with 8 decimals of scale refuses a feed that
/// reports 6: read at the wrong scale, $165 would be $1.65.
#[test]
fn swap_rejects_oracle_scale_mismatch() {
    let test = &mut new_test();
    let env = setup(test);
    let mut data = Vec::with_capacity(36);
    data.extend_from_slice(&(165i128 * 10i128.pow(6)).to_le_bytes());
    data.extend_from_slice(&(ORACLE_SCALE - 2).to_le_bytes());
    data.extend_from_slice(&SLOT.to_le_bytes());
    data.extend_from_slice(&0u64.to_le_bytes());
    set_feed_data(test, data);
    fund_trader(
        test,
        TRADER,
        TRADER_BASE,
        TRADER_QUOTE,
        0,
        FIVE_NVDAX_AT_THE_ASK,
    );
    swap(
        test,
        &env,
        TRADER,
        TRADER_BASE,
        TRADER_QUOTE,
        DIRECTION_BUY_BASE,
        FIVE_NVDAX_AT_THE_ASK,
        0,
    )
    .fails(ProgramError::Custom(error::ORACLE_SCALE_MISMATCH));
}

/// A feed account owned by the recorded oracle program but too short to hold
/// the price layout is refused before a byte of it is decoded.
#[test]
fn swap_rejects_oracle_data_too_short() {
    let test = &mut new_test();
    let env = setup(test);
    // The layout needs 36 bytes; keep the price and the scale.
    let mut data = Vec::with_capacity(20);
    data.extend_from_slice(&dollars(165).to_le_bytes());
    data.extend_from_slice(&ORACLE_SCALE.to_le_bytes());
    set_feed_data(test, data);
    fund_trader(
        test,
        TRADER,
        TRADER_BASE,
        TRADER_QUOTE,
        0,
        FIVE_NVDAX_AT_THE_ASK,
    );
    swap(
        test,
        &env,
        TRADER,
        TRADER_BASE,
        TRADER_QUOTE,
        DIRECTION_BUY_BASE,
        FIVE_NVDAX_AT_THE_ASK,
        0,
    )
    .fails(ProgramError::Custom(error::ORACLE_DATA_TOO_SHORT));
}

/// One minor unit of USDC (0.000001) at the $165.165 ask buys 0.0000000060546
/// NVDAx, which floors to zero minor units. The market refuses rather than
/// take the trader's input for nothing.
#[test]
fn swap_rejects_amount_that_rounds_to_zero() {
    let test = &mut new_test();
    let env = setup(test);
    fund_trader(test, TRADER, TRADER_BASE, TRADER_QUOTE, 0, 1);
    swap(
        test,
        &env,
        TRADER,
        TRADER_BASE,
        TRADER_QUOTE,
        DIRECTION_BUY_BASE,
        1,
        0,
    )
    .fails(ProgramError::Custom(error::AMOUNT_ROUNDS_TO_ZERO));
    assert_eq!(test.tokens(TRADER_QUOTE), 1);
}

/// While the operator has pulled its quotes, nobody can swap; unpausing
/// restores the exact same quote.
#[test]
fn swap_rejects_when_paused() {
    let test = &mut new_test();
    let env = setup(test);
    set_quote(test, OPERATOR, SPREAD_BPS, 1).succeeds();

    fund_trader(
        test,
        TRADER,
        TRADER_BASE,
        TRADER_QUOTE,
        0,
        FIVE_NVDAX_AT_THE_ASK,
    );
    swap(
        test,
        &env,
        TRADER,
        TRADER_BASE,
        TRADER_QUOTE,
        DIRECTION_BUY_BASE,
        FIVE_NVDAX_AT_THE_ASK,
        0,
    )
    .fails(ProgramError::Custom(error::MARKET_PAUSED));

    set_quote(test, OPERATOR, SPREAD_BPS, 0).succeeds();
    swap(
        test,
        &env,
        TRADER,
        TRADER_BASE,
        TRADER_QUOTE,
        DIRECTION_BUY_BASE,
        FIVE_NVDAX_AT_THE_ASK,
        FIVE_NVDAX,
    )
    .succeeds();
}

#[test]
fn swap_rejects_zero_amount() {
    let test = &mut new_test();
    let env = setup(test);
    fund_trader(test, TRADER, TRADER_BASE, TRADER_QUOTE, 0, ONE_USDC);
    swap(
        test,
        &env,
        TRADER,
        TRADER_BASE,
        TRADER_QUOTE,
        DIRECTION_BUY_BASE,
        0,
        0,
    )
    .fails(ProgramError::Custom(error::ZERO_AMOUNT));
}

/// A buy bigger than the base inventory is rejected whole — a prop AMM never
/// partially fills, and never prices what it cannot deliver.
#[test]
fn swap_rejects_insufficient_inventory() {
    let test = &mut new_test();
    let env = setup(test);
    // 1,100 NVDAx at $165.165 ≈ 181,681.50 USDC — affordable for the trader,
    // but the vault only holds 1,000 NVDAx.
    let quote_in = 181_681_500_000;
    fund_trader(test, TRADER, TRADER_BASE, TRADER_QUOTE, 0, quote_in);
    swap(
        test,
        &env,
        TRADER,
        TRADER_BASE,
        TRADER_QUOTE,
        DIRECTION_BUY_BASE,
        quote_in,
        0,
    )
    .fails(ProgramError::Custom(error::INSUFFICIENT_INVENTORY));
}

/// The mints, the feed and the clock, with Maria (`OPERATOR`) and Mallory as
/// funded wallets and no market yet.
fn world_without_a_market(test: &mut Test) {
    add_wallet(test, OPERATOR);
    add_wallet(test, MALLORY);
    add_mint(test, BASE_MINT, NVDAX_DECIMALS);
    add_mint(test, QUOTE_MINT, USDC_DECIMALS);
    set_feed(test, dollars(165), 0);
    set_clock(test);
}

/// Anyone may create a market. Mallory creates one for the NVDAx/USDC pair
/// first, with a 99.99% spread and the same `market_id` Maria (`OPERATOR`)
/// is about to use. A market's address includes its creator, so Mallory's
/// market is at a different address and Maria still creates hers.
#[test]
fn mallory_creating_a_market_does_not_stop_maria_creating_hers() {
    let test = &mut new_test();
    world_without_a_market(test);
    let mallory_market = market_address_of(MALLORY, MARKET_ID);
    let maria_market = market_address_of(OPERATOR, MARKET_ID);
    assert_ne!(mallory_market, maria_market);

    init_market_as(test, MALLORY, MARKET_ID, 9_999).succeeds();
    assert!(
        !test.exists(maria_market),
        "Mallory's market took the address of Maria's"
    );
    init_market_as(test, OPERATOR, MARKET_ID, SPREAD_BPS).succeeds();

    let mallory_state = test.read::<Market>(&mallory_market);
    assert_eq!(mallory_state.operator, MALLORY);
    assert_eq!(mallory_state.market_id, MARKET_ID);
    assert_eq!(mallory_state.spread_bps, 9_999);
    let maria_state = test.read::<Market>(&maria_market);
    assert_eq!(maria_state.operator, OPERATOR);
    assert_eq!(maria_state.market_id, MARKET_ID);
    assert_eq!(maria_state.spread_bps, SPREAD_BPS);
}

/// The `market_id` is a seed of the address, so Maria can run a second
/// market for the same pair, here with a wider spread.
#[test]
fn one_operator_can_create_two_markets_for_the_same_pair() {
    let test = &mut new_test();
    world_without_a_market(test);
    let first = market_address_of(OPERATOR, 0);
    let second = market_address_of(OPERATOR, 1);
    assert_ne!(first, second);

    init_market_as(test, OPERATOR, 0, SPREAD_BPS).succeeds();
    init_market_as(test, OPERATOR, 1, 50).succeeds();

    let first_state = test.read::<Market>(&first);
    assert_eq!(first_state.market_id, 0);
    assert_eq!(first_state.spread_bps, SPREAD_BPS);
    let second_state = test.read::<Market>(&second);
    assert_eq!(second_state.operator, OPERATOR);
    assert_eq!(second_state.market_id, 1);
    assert_eq!(second_state.spread_bps, 50);
    assert_ne!(first_state.base_vault, second_state.base_vault);
    assert_ne!(first_state.quote_vault, second_state.quote_vault);
}

/// Mallory is the operator of her own market for the pair. That gives her
/// nothing on Maria's: every operator instruction checks the signer against
/// the operator stored on the market it is given.
#[test]
fn mallory_cannot_operate_marias_market() {
    let test = &mut new_test();
    let env = setup(test);
    fund_trader(test, MALLORY, MALLORY_BASE, MALLORY_QUOTE, ONE_NVDAX, 0);
    init_market_as(test, MALLORY, MARKET_ID, 9_999).succeeds();

    set_quote_on(test, env.market, MALLORY, 9_999, 1).fails(Error::HasOne);
    deposit_inventory(
        test,
        &env,
        MALLORY,
        MALLORY_BASE,
        MALLORY_QUOTE,
        ONE_NVDAX,
        0,
    )
    .fails(Error::HasOne);
    withdraw_inventory(
        test,
        &env,
        MALLORY,
        MALLORY_BASE,
        MALLORY_QUOTE,
        1_000 * ONE_NVDAX,
        200_000 * ONE_USDC,
    )
    .fails(Error::HasOne);
    close_market(test, &env, MALLORY).fails(Error::HasOne);

    let state = test.read::<Market>(&env.market);
    assert_eq!(state.operator, OPERATOR);
    assert_eq!(state.spread_bps, SPREAD_BPS);
    assert_eq!(state.paused, 0);
    expect(test)
        .has_tokens(env.base_vault, 1_000 * ONE_NVDAX)
        .has_tokens(env.quote_vault, 200_000 * ONE_USDC);
}

/// One creator, one pair and one `market_id` name one address, and an
/// address that already holds a market cannot be created again.
#[test]
fn creating_the_same_market_twice_fails() {
    let test = &mut new_test();
    world_without_a_market(test);
    init_market_as(test, OPERATOR, MARKET_ID, SPREAD_BPS).succeeds();
    // The System Program refuses to create an account that already exists,
    // with its `AccountAlreadyInUse` error, which is code 0. That is the
    // same number as this program's `ZERO_AMOUNT`, but `initialize_market`
    // never returns `ZERO_AMOUNT`.
    init_market_as(test, OPERATOR, MARKET_ID, 50).fails(ProgramError::Custom(0));
    let state = test.read::<Market>(&market_address());
    assert_eq!(state.spread_bps, SPREAD_BPS);
}

#[test]
fn initialize_market_rejects_zero_spread() {
    let test = &mut new_test();
    let (_env, outcome) = base_world(test, 0);
    outcome.fails(ProgramError::Custom(error::INVALID_PARAMETER));
}

#[test]
fn initialize_market_rejects_full_spread() {
    let test = &mut new_test();
    let (_env, outcome) = base_world(test, 10_000);
    outcome.fails(ProgramError::Custom(error::INVALID_PARAMETER));
}

#[test]
fn set_quote_rejects_invalid_spread() {
    let test = &mut new_test();
    setup(test);
    set_quote(test, OPERATOR, 0, 0).fails(ProgramError::Custom(error::INVALID_PARAMETER));
    set_quote(test, OPERATOR, 10_000, 0).fails(ProgramError::Custom(error::INVALID_PARAMETER));
}
