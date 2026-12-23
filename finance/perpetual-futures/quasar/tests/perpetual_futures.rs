//! quasar-test integration tests. They exercise the full lifecycle: pool
//! initialization, liquidity add/remove, opening/closing/liquidating leveraged
//! positions, fee collection, the price average and its band, the
//! oracle/margin checks, and the haircut, profit warm-up and insurance fund.

use {
    quasar_lang::{
        Address, ProgramError,
        client::Instruction,
        sysvar::{Clock, LastRestartSlot, Rent, SysvarData},
        wrapper::ProgramId,
    },
    quasar_perpetual_futures::{
        AddLiquidityArgs, ClosePositionArgs, ID, InitializePoolArgs, OpenPositionArgs,
        RemoveLiquidityArgs,
        constants::{MAX_FUNDING_RATE_PER_SECOND, SIDE_LONG, SIDE_SHORT},
        instructions::shared::{
            basis_points_of, basis_points_of_rounded_down, error, position_funding, position_pnl,
        },
        state::{Pool, Position},
    },
    quasar_spl::token::{Error as TokenCheckError, Token},
    quasar_test::{Outcome, Test},
    solana_program_option::COption,
    solana_program_pack::Pack,
    spl_token_interface::state::{Account as SplTokenAccount, AccountState, Mint as SplMint},
};

const ONE_USDC: u64 = 1_000_000;
const ORACLE_SCALE: u32 = 8;
// The harness starts at the default slot (0); the feed is stamped with the
// same slot so the staleness check passes.
const SLOT: u64 = 0;
/// How fast the funding tests move the slot while the clock moves: five a
/// second, the network's 200 ms target, so prices age as they would.
const SLOTS_PER_SECOND: u64 = 5;

// A wallet's starting balance, 10 SOL.
const WALLET_LAMPORTS: u64 = 10_000_000_000;

const SYSTEM: Address = Address::new_from_array([0; 32]);
const SYSVAR_OWNER: Address =
    Address::from_str_const("Sysvar1111111111111111111111111111111111111");

// Deterministic addresses.
const ADMIN: Address = Address::new_from_array([1; 32]);
const COLLATERAL_MINT: Address = Address::new_from_array([2; 32]);
const FEED: Address = Address::new_from_array([3; 32]);
const PROVIDER: Address = Address::new_from_array([4; 32]);
const PROVIDER_COLLATERAL: Address = Address::new_from_array([5; 32]);
const PROVIDER_LP: Address = Address::new_from_array([6; 32]);
const TRADER: Address = Address::new_from_array([7; 32]);
const TRADER_COLLATERAL: Address = Address::new_from_array([8; 32]);
const LIQUIDATOR: Address = Address::new_from_array([9; 32]);
const LIQUIDATOR_COLLATERAL: Address = Address::new_from_array([10; 32]);
const ADMIN_COLLATERAL: Address = Address::new_from_array([11; 32]);
const VICTIM: Address = Address::new_from_array([12; 32]);
const VICTIM_COLLATERAL: Address = Address::new_from_array([13; 32]);
const VICTIM_LP: Address = Address::new_from_array([14; 32]);
const OPERATOR_WALLET: Address = Address::new_from_array([15; 32]);
const OPERATOR_COLLATERAL: Address = Address::new_from_array([16; 32]);
const KEEPER: Address = Address::new_from_array([17; 32]);
const SECOND_TRADER: Address = Address::new_from_array([18; 32]);
const SECOND_TRADER_COLLATERAL: Address = Address::new_from_array([19; 32]);
// A program that is not the one the pool recorded as its feed's owner.
const OTHER_PROGRAM: Address = Address::new_from_array([20; 32]);
const LIQUIDATOR_SECOND_COLLATERAL: Address = Address::new_from_array([21; 32]);
// Two wallets that create pools of their own.
const ALICE: Address = Address::new_from_array([98; 32]);
const MALLORY: Address = Address::new_from_array([99; 32]);

// Matches `PRICE_AVERAGE_WINDOW_SECONDS`: one fold after this many seconds
// replaces the pool's average price with the oracle price.
const PRICE_AVERAGE_WINDOW_SECONDS: i64 = 600;

// Ten years, in seconds.
const TEN_YEARS: i64 = 315_360_000;

// The test pool's profit warm-up: a position can be closed at a profit from
// this many slots after it opened.
const PROFIT_WARMUP_SLOTS: u64 = 10;

// Matches `HAIRCUT_PRECISION`: a haircut ratio of one.
const HAIRCUT_PRECISION: u64 = 1_000_000_000;
// Matches `FUNDING_PRECISION`: the fixed point the funding rate and index are
// carried in, so a position's funding is `size * rate * seconds / this`.
const FUNDING_PRECISION: u64 = 1_000_000_000;

/// The program and classic SPL Token. The System Program and the Clock and
/// Rent sysvars are always there.
fn new_test() -> Test {
    let mut test = Test::new(ID, "quasar_perpetual_futures");
    test.add_elf(Token::ID, Test::spl_token_elf());
    test
}

/// An account as the harness holds it.
struct Snapshot {
    data: Vec<u8>,
}

/// Reads and writes of the harness's accounts that the tests share.
trait World {
    /// The account at `key`, or `None` if it holds no lamports and no data:
    /// a closed account, or one no instruction created, is an empty system
    /// account here.
    fn find(&self, key: Address) -> Option<Snapshot>;
    /// A token account's balance.
    fn tokens(&self, key: Address) -> u64;
    /// Builds `instruction`, adding the accounts it will create, and runs it.
    fn send(&mut self, instruction: impl Ix) -> Outcome;
}

impl World for Test {
    fn find(&self, key: Address) -> Option<Snapshot> {
        self.state()
            .into_iter()
            .find(|(known, _, lamports, data)| *known == key && (*lamports > 0 || !data.is_empty()))
            .map(|(_, _, _, data)| Snapshot { data })
    }

    fn tokens(&self, key: Address) -> u64 {
        SplTokenAccount::unpack(self.data(&key))
            .unwrap_or_else(|error| panic!("{key} is not a token account: {error}"))
            .amount
    }

    fn send(&mut self, instruction: impl Ix) -> Outcome {
        let instruction = instruction.build(self);
        self.run(instruction)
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

fn add_mint(test: &mut Test, key: Address, authority: Address, decimals: u8) {
    let mut data = vec![0; SplMint::LEN];
    SplMint {
        mint_authority: COption::Some(authority),
        supply: 0,
        decimals,
        is_initialized: true,
        freeze_authority: COption::None,
    }
    .pack_into_slice(&mut data);
    let lamports = test.rent(SplMint::LEN);
    test.set(key, Token::ID, lamports, data);
}

fn add_token_account(test: &mut Test, key: Address, mint: Address, owner: Address, amount: u64) {
    let mut data = vec![0; SplTokenAccount::LEN];
    SplTokenAccount {
        mint,
        owner,
        amount,
        state: AccountState::Initialized,
        ..SplTokenAccount::default()
    }
    .pack_into_slice(&mut data);
    let lamports = test.rent(SplTokenAccount::LEN);
    test.set(key, Token::ID, lamports, data);
}

/// The System Program's `AccountAlreadyInUse` error: an account already
/// exists at the address a create was asked for.
const SYSTEM_ACCOUNT_ALREADY_IN_USE: u32 = 0;

/// The pool id the tests' main pool is created with.
const POOL_ID: u64 = 1;

/// The tests' main pool: the one `ADMIN` creates with `POOL_ID`.
fn pool_address() -> Address {
    pool_address_for(&ADMIN, POOL_ID)
}

/// The address of the pool `creator` makes with `pool_id` for the collateral
/// token and the oracle feed.
fn pool_address_for(creator: &Address, pool_id: u64) -> Address {
    Address::find_program_address(
        &[
            b"pool",
            COLLATERAL_MINT.as_ref(),
            FEED.as_ref(),
            creator.as_ref(),
            &pool_id.to_le_bytes(),
        ],
        &ID,
    )
    .0
}

fn lp_mint_address(pool: &Address) -> Address {
    Address::find_program_address(&[b"lp_mint", pool.as_ref()], &ID).0
}

fn vault_address(pool: &Address) -> Address {
    Address::find_program_address(&[b"vault", pool.as_ref()], &ID).0
}

fn position_address(pool: &Address, owner: &Address) -> Address {
    Address::find_program_address(&[b"position", pool.as_ref(), owner.as_ref()], &ID).0
}

fn dollars(whole: i128) -> i128 {
    whole * 10i128.pow(ORACLE_SCALE)
}

/// A feed account in this program's layout: price (i128), scale (u32),
/// last_update_slot (u64), confidence (u64), owned by the system program,
/// which the pool therefore records as the feed's owning program. The tests
/// own this; production reads a real feed.
fn set_feed(test: &mut Test, price: i128, confidence: u64) {
    set_feed_at_slot(test, price, SLOT, confidence);
}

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

/// Pin the Clock sysvar account at `slot` and `unix_timestamp`. Price freshness
/// is counted in the slot; funding is counted in the timestamp. Clock's bincode
/// layout is the raw little-endian fields: slot, epoch_start_timestamp, epoch,
/// leader_schedule_epoch, unix_timestamp. The runtime fills its sysvar cache
/// from the accounts it is given, so `Sysvar<Clock>` sees it.
fn set_clock_at(test: &mut Test, slot: u64, unix_timestamp: i64) {
    let mut data = Vec::with_capacity(40);
    data.extend_from_slice(&slot.to_le_bytes());
    data.extend_from_slice(&0i64.to_le_bytes());
    data.extend_from_slice(&0u64.to_le_bytes());
    data.extend_from_slice(&0u64.to_le_bytes());
    data.extend_from_slice(&unix_timestamp.to_le_bytes());
    test.set(Clock::ID, SYSVAR_OWNER, 1_169_280, data);
}

/// The Clock's `(slot, unix_timestamp)`, as `set_clock_at` last pinned them;
/// the harness's default of slot 0 and timestamp 0 before that.
fn clock(test: &Test) -> (u64, i64) {
    match test.find(Clock::ID) {
        Some(account) if account.data.len() >= 40 => (
            u64::from_le_bytes(account.data[0..8].try_into().unwrap()),
            i64::from_le_bytes(account.data[32..40].try_into().unwrap()),
        ),
        _ => (0, 0),
    }
}

/// Move the slot forward by the profit warm-up, leaving the timestamp where it
/// is, so a position opened in the current slot can be closed at a profit.
/// The feed stays fresh: it is far fewer slots than the staleness bound.
fn pass_warmup(test: &mut Test) {
    let (slot, unix_timestamp) = clock(test);
    set_clock_at(test, slot + PROFIT_WARMUP_SLOTS, unix_timestamp);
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

/// An instruction the tests send, named and laid out as the 0.1.0 client's
/// builders were: the pool's PDAs, the programs and the sysvars are derived,
/// not passed.
trait Ix {
    fn build(self, test: &mut Test) -> Instruction;
}

struct InitializePoolInstruction {
    authority: Address,
    collateral_mint: Address,
    oracle_feed: Address,
    pool_id: u64,
    /// The pool account to name. `None` names the address derived from the
    /// token, the feed, `authority` and `pool_id`.
    pool: Option<Address>,
    oracle_scale: u32,
    funding_rate_per_second: u64,
    open_fee_bps: u16,
    close_fee_bps: u16,
    initial_margin_bps: u16,
    maintenance_margin_bps: u16,
    liquidation_fee_bps: u16,
    max_confidence_bps: u16,
    max_price_deviation_bps: u16,
    insurance_fee_bps: u16,
    profit_warmup_slots: u64,
}

impl Ix for InitializePoolInstruction {
    fn build(self, test: &mut Test) -> Instruction {
        let pool = self.pool.unwrap_or_else(|| {
            Address::find_program_address(
                &[
                    b"pool",
                    self.collateral_mint.as_ref(),
                    self.oracle_feed.as_ref(),
                    self.authority.as_ref(),
                    &self.pool_id.to_le_bytes(),
                ],
                &ID,
            )
            .0
        });
        let lp_mint = lp_mint_address(&pool);
        let custody_vault = vault_address(&pool);
        for key in [pool, lp_mint, custody_vault] {
            add_empty(test, key);
        }
        quasar_perpetual_futures::initialize_pool::instruction(
            (
                self.authority,
                pool,
                self.collateral_mint,
                self.oracle_feed,
                lp_mint,
                custody_vault,
                Token::ID,
                SYSTEM,
                Clock::ID,
                Rent::ID,
            ),
            InitializePoolArgs {
                pool_id: self.pool_id,
                oracle_scale: self.oracle_scale,
                funding_rate_per_second: self.funding_rate_per_second,
                open_fee_bps: self.open_fee_bps,
                close_fee_bps: self.close_fee_bps,
                initial_margin_bps: self.initial_margin_bps,
                maintenance_margin_bps: self.maintenance_margin_bps,
                liquidation_fee_bps: self.liquidation_fee_bps,
                max_confidence_bps: self.max_confidence_bps,
                max_price_deviation_bps: self.max_price_deviation_bps,
                insurance_fee_bps: self.insurance_fee_bps,
                profit_warmup_slots: self.profit_warmup_slots,
            },
        )
    }
}

struct AddLiquidityInstruction {
    provider: Address,
    oracle_feed: Address,
    collateral_mint: Address,
    custody_vault: Address,
    provider_collateral: Address,
    provider_lp: Address,
    amount: u64,
    minimum_shares_out: u64,
}

impl Ix for AddLiquidityInstruction {
    fn build(self, test: &mut Test) -> Instruction {
        let pool = pool_address();
        add_empty(test, self.provider_lp);
        quasar_perpetual_futures::add_liquidity::instruction(
            (
                self.provider,
                pool,
                self.oracle_feed,
                self.collateral_mint,
                lp_mint_address(&pool),
                self.custody_vault,
                self.provider_collateral,
                self.provider_lp,
                Token::ID,
                SYSTEM,
                Clock::ID,
            ),
            AddLiquidityArgs {
                amount: self.amount,
                minimum_shares_out: self.minimum_shares_out,
            },
        )
    }
}

struct RemoveLiquidityInstruction {
    provider: Address,
    oracle_feed: Address,
    collateral_mint: Address,
    custody_vault: Address,
    provider_collateral: Address,
    provider_lp: Address,
    shares: u64,
    minimum_amount_out: u64,
}

impl Ix for RemoveLiquidityInstruction {
    fn build(self, test: &mut Test) -> Instruction {
        let pool = pool_address();
        add_empty(test, self.provider_collateral);
        quasar_perpetual_futures::remove_liquidity::instruction(
            (
                self.provider,
                pool,
                self.oracle_feed,
                self.collateral_mint,
                lp_mint_address(&pool),
                self.custody_vault,
                self.provider_collateral,
                self.provider_lp,
                Token::ID,
                SYSTEM,
                Clock::ID,
            ),
            RemoveLiquidityArgs {
                shares: self.shares,
                minimum_amount_out: self.minimum_amount_out,
            },
        )
    }
}

struct OpenPositionInstruction {
    owner: Address,
    oracle_feed: Address,
    collateral_mint: Address,
    custody_vault: Address,
    trader_collateral: Address,
    side: u8,
    collateral_amount: u64,
    size: u64,
    acceptable_price: u64,
}

impl Ix for OpenPositionInstruction {
    fn build(self, test: &mut Test) -> Instruction {
        let pool = pool_address();
        let position = position_address(&pool, &self.owner);
        add_empty(test, position);
        quasar_perpetual_futures::open_position::instruction(
            (
                self.owner,
                pool,
                position,
                self.oracle_feed,
                self.collateral_mint,
                self.custody_vault,
                self.trader_collateral,
                Token::ID,
                SYSTEM,
                Clock::ID,
                Rent::ID,
            ),
            OpenPositionArgs {
                side: self.side,
                collateral_amount: self.collateral_amount,
                size: self.size,
                acceptable_price: self.acceptable_price,
            },
        )
    }
}

struct ClosePositionInstruction {
    owner: Address,
    oracle_feed: Address,
    collateral_mint: Address,
    custody_vault: Address,
    trader_collateral: Address,
    minimum_payout: u64,
}

impl Ix for ClosePositionInstruction {
    fn build(self, _test: &mut Test) -> Instruction {
        let pool = pool_address();
        quasar_perpetual_futures::close_position::instruction(
            (
                self.owner,
                pool,
                position_address(&pool, &self.owner),
                self.oracle_feed,
                self.collateral_mint,
                self.custody_vault,
                self.trader_collateral,
                Token::ID,
                SYSTEM,
                Clock::ID,
            ),
            ClosePositionArgs {
                minimum_payout: self.minimum_payout,
            },
        )
    }
}

struct LiquidatePositionInstruction {
    liquidator: Address,
    owner: Address,
    oracle_feed: Address,
    collateral_mint: Address,
    custody_vault: Address,
    trader_collateral: Address,
    liquidator_collateral: Address,
}

impl Ix for LiquidatePositionInstruction {
    fn build(self, test: &mut Test) -> Instruction {
        let pool = pool_address();
        add_empty(test, self.liquidator_collateral);
        quasar_perpetual_futures::liquidate_position::instruction(
            (
                self.liquidator,
                self.owner,
                pool,
                position_address(&pool, &self.owner),
                self.oracle_feed,
                self.collateral_mint,
                self.custody_vault,
                self.trader_collateral,
                self.liquidator_collateral,
                Token::ID,
                SYSTEM,
                Clock::ID,
            ),
            (),
        )
    }
}

struct CollectFeesInstruction {
    authority: Address,
    pool: Address,
    oracle_feed: Address,
    collateral_mint: Address,
    custody_vault: Address,
    authority_collateral: Address,
}

impl Ix for CollectFeesInstruction {
    fn build(self, test: &mut Test) -> Instruction {
        add_empty(test, self.authority_collateral);
        quasar_perpetual_futures::collect_fees::instruction(
            (
                self.authority,
                self.pool,
                self.oracle_feed,
                self.collateral_mint,
                self.custody_vault,
                self.authority_collateral,
                Token::ID,
                SYSTEM,
            ),
            (),
        )
    }
}

struct UpdatePriceAverageInstruction {
    caller: Address,
    oracle_feed: Address,
    collateral_mint: Address,
}

impl Ix for UpdatePriceAverageInstruction {
    fn build(self, _test: &mut Test) -> Instruction {
        quasar_perpetual_futures::update_price_average::instruction(
            (
                self.caller,
                pool_address(),
                self.oracle_feed,
                self.collateral_mint,
                Clock::ID,
            ),
            (),
        )
    }
}

fn init_pool(test: &mut Test, maintenance_margin_bps: u16, close_fee_bps: u16) -> Outcome {
    init_pool_with_funding(test, maintenance_margin_bps, close_fee_bps, 0)
}

fn init_pool_with_funding(
    test: &mut Test,
    maintenance_margin_bps: u16,
    close_fee_bps: u16,
    funding_rate_per_second: u64,
) -> Outcome {
    test.send(InitializePoolInstruction {
        maintenance_margin_bps,
        close_fee_bps,
        funding_rate_per_second,
        ..default_initialize_pool()
    })
}

/// The pool every test uses unless it overrides a parameter: 0.1% open and
/// close fees, half of each fee paid into the insurance fund, a 10% initial
/// margin (10x leverage), a 5% maintenance margin, a 1% liquidation fee, a 1%
/// maximum confidence band, a 20% price band around the pool's average price,
/// a 10-slot profit warm-up, and no funding.
fn default_initialize_pool() -> InitializePoolInstruction {
    InitializePoolInstruction {
        authority: ADMIN,
        collateral_mint: COLLATERAL_MINT,
        oracle_feed: FEED,
        pool_id: POOL_ID,
        pool: None,
        oracle_scale: ORACLE_SCALE,
        funding_rate_per_second: 0,
        open_fee_bps: 10,
        close_fee_bps: 10,
        initial_margin_bps: 1_000,
        maintenance_margin_bps: 500,
        liquidation_fee_bps: 100,
        max_confidence_bps: 100,
        max_price_deviation_bps: 2_000,
        insurance_fee_bps: 5_000,
        profit_warmup_slots: PROFIT_WARMUP_SLOTS,
    }
}

/// The world `initialize_pool` needs: the admin, the collateral mint, and a
/// feed at $100.
fn add_pool_prerequisites(test: &mut Test) {
    add_wallet(test, ADMIN);
    add_mint(test, COLLATERAL_MINT, ADMIN, 6);
    set_feed(test, dollars(100), 0);
}

/// The pool and its derived PDAs.
struct Env {
    pool: Address,
    lp_mint: Address,
    custody_vault: Address,
}

/// Build a world with a collateral mint, an oracle feed at $100, and an
/// initialized pool with the parameters in `default_initialize_pool`.
fn setup(test: &mut Test) -> Env {
    setup_with_funding(test, 0)
}

/// Like `setup`, but with a non-zero per-second funding rate so funding accrues
/// as time passes.
fn setup_with_funding(test: &mut Test, funding_rate_per_second: u64) -> Env {
    setup_with(
        test,
        InitializePoolInstruction {
            funding_rate_per_second,
            ..default_initialize_pool()
        },
    )
}

/// Like `setup`, but initializing the pool with `instruction`.
fn setup_with(test: &mut Test, instruction: InitializePoolInstruction) -> Env {
    add_pool_prerequisites(test);
    test.send(instruction).succeeds();

    let pool = pool_address();
    Env {
        pool,
        lp_mint: lp_mint_address(&pool),
        custody_vault: vault_address(&pool),
    }
}

/// Fund a wallet with a collateral token account.
fn fund(test: &mut Test, wallet: Address, collateral_account: Address, collateral: u64) {
    add_wallet(test, wallet);
    add_token_account(
        test,
        collateral_account,
        COLLATERAL_MINT,
        wallet,
        collateral,
    );
}

fn add_liquidity(test: &mut Test, env: &Env, amount: u64) -> Outcome {
    test.send(AddLiquidityInstruction {
        provider: PROVIDER,
        oracle_feed: FEED,
        collateral_mint: COLLATERAL_MINT,
        custody_vault: env.custody_vault,
        provider_collateral: PROVIDER_COLLATERAL,
        provider_lp: PROVIDER_LP,
        amount,
        minimum_shares_out: 0,
    })
}

fn remove_liquidity(test: &mut Test, env: &Env, shares: u64) -> Outcome {
    test.send(RemoveLiquidityInstruction {
        provider: PROVIDER,
        oracle_feed: FEED,
        collateral_mint: COLLATERAL_MINT,
        custody_vault: env.custody_vault,
        provider_collateral: PROVIDER_COLLATERAL,
        provider_lp: PROVIDER_LP,
        shares,
        minimum_amount_out: 0,
    })
}

fn open_position(test: &mut Test, env: &Env, side: u8, collateral: u64, size: u64) -> Outcome {
    open_position_for(test, env, TRADER, TRADER_COLLATERAL, side, collateral, size)
}

fn open_position_for(
    test: &mut Test,
    env: &Env,
    owner: Address,
    owner_collateral: Address,
    side: u8,
    collateral: u64,
    size: u64,
) -> Outcome {
    test.send(OpenPositionInstruction {
        owner,
        oracle_feed: FEED,
        collateral_mint: COLLATERAL_MINT,
        custody_vault: env.custody_vault,
        trader_collateral: owner_collateral,
        side,
        collateral_amount: collateral,
        size,
        acceptable_price: 0,
    })
}

/// `LIQUIDATOR` liquidates `TRADER`'s position.
fn liquidate(test: &mut Test, env: &Env) -> Outcome {
    if test.find(LIQUIDATOR).is_none() {
        add_wallet(test, LIQUIDATOR);
    }
    test.send(LiquidatePositionInstruction {
        liquidator: LIQUIDATOR,
        owner: TRADER,
        oracle_feed: FEED,
        collateral_mint: COLLATERAL_MINT,
        custody_vault: env.custody_vault,
        trader_collateral: TRADER_COLLATERAL,
        liquidator_collateral: LIQUIDATOR_COLLATERAL,
    })
}

/// Assert the custody vault holds exactly what the pool's ledger says it
/// does: liquidity, open positions' collateral, program fees and the
/// insurance fund.
fn assert_vault_matches_ledger(test: &Test, env: &Env) {
    let pool = test.read::<Pool>(&env.pool);
    assert_eq!(
        test.tokens(env.custody_vault),
        pool.liquidity + pool.total_collateral + pool.program_fees + pool.insurance_fund
    );
}

/// The pool's `(average_price, last_oracle_price, average_price_timestamp)`.
fn pool_state(test: &Test, env: &Env) -> (u64, u64, i64) {
    let pool = test.read::<Pool>(&env.pool);
    (
        pool.average_price,
        pool.last_oracle_price,
        pool.average_price_timestamp,
    )
}

/// Move the clock `seconds` past the pool's last average fold, publish `price`
/// at the new slot, and call `update_price_average`, which credits those
/// seconds to the price seen at the previous read and records `price`.
fn update_average_after(test: &mut Test, env: &Env, seconds: i64, price: i128) -> Outcome {
    let (_, _, last_fold) = pool_state(test, env);
    let timestamp = last_fold + seconds;
    let slot = timestamp as u64 * SLOTS_PER_SECOND;
    set_clock_at(test, slot, timestamp);
    set_feed_at_slot(test, price, slot, 0);
    if test.find(KEEPER).is_none() {
        add_wallet(test, KEEPER);
    }
    test.send(UpdatePriceAverageInstruction {
        caller: KEEPER,
        oracle_feed: FEED,
        collateral_mint: COLLATERAL_MINT,
    })
}

fn close_position(test: &mut Test, env: &Env) -> Outcome {
    close_position_for(test, env, TRADER, TRADER_COLLATERAL)
}

fn close_position_for(
    test: &mut Test,
    env: &Env,
    owner: Address,
    owner_collateral: Address,
) -> Outcome {
    test.send(ClosePositionInstruction {
        owner,
        oracle_feed: FEED,
        collateral_mint: COLLATERAL_MINT,
        custody_vault: env.custody_vault,
        trader_collateral: owner_collateral,
        minimum_payout: 0,
    })
}

#[test]
fn initialize_pool_creates_pool_vault_and_lp_mint() {
    let test = &mut new_test();
    let env = setup(test);
    // The pool, vault, and liquidity-provider mint were created, and the pool
    // recorded the program that owned the feed.
    assert!(test.find(env.pool).is_some());
    let pool = test.read::<Pool>(&env.pool);
    assert_eq!(pool.price_feed_program, SYSTEM);
    assert_eq!(pool.authority, ADMIN);
    assert_eq!(pool.pool_id, POOL_ID);
    let custody_vault = test.find(env.custody_vault).unwrap();
    let lp_mint = test.find(env.lp_mint).unwrap();

    // The pool account itself owns the custody vault and is the LP mint's
    // authority; there is no separate signing PDA. A token account keeps its
    // owner at bytes 32..64, and a mint keeps its authority at bytes 4..36
    // behind a four-byte `COption` tag.
    let vault_owner = Address::new_from_array(custody_vault.data[32..64].try_into().unwrap());
    assert_eq!(vault_owner, env.pool);
    let mint_authority = Address::new_from_array(lp_mint.data[4..36].try_into().unwrap());
    assert_eq!(mint_authority, env.pool);
}

/// Anyone can create a pool. Alice (`ALICE`) wants a pool for this collateral
/// token and oracle feed with pool id 7. Mallory (`MALLORY`) creates one
/// first, for the same token and feed with the same id, and with a 99.99%
/// open fee. A pool's address includes its creator, so Mallory's pool is at a
/// different address: Alice still creates hers, with her own fees, and each
/// is the authority of her own pool only.
#[test]
fn two_creators_get_different_pools_for_the_same_token_and_feed() {
    let test = &mut new_test();
    add_pool_prerequisites(test);
    add_wallet(test, ALICE);
    add_wallet(test, MALLORY);
    let pool_id = 7;
    let alice_pool = pool_address_for(&ALICE, pool_id);
    let mallory_pool = pool_address_for(&MALLORY, pool_id);
    assert_ne!(alice_pool, mallory_pool);

    test.send(InitializePoolInstruction {
        authority: MALLORY,
        pool_id,
        open_fee_bps: 9_999,
        ..default_initialize_pool()
    })
    .succeeds();
    assert!(
        test.find(alice_pool).is_none(),
        "Mallory's pool took Alice's address"
    );
    test.send(InitializePoolInstruction {
        authority: ALICE,
        pool_id,
        ..default_initialize_pool()
    })
    .succeeds();

    let alice_state = test.read::<Pool>(&alice_pool);
    assert_eq!(alice_state.authority, ALICE);
    assert_eq!(alice_state.pool_id, pool_id);
    assert_eq!(alice_state.collateral_mint, COLLATERAL_MINT);
    assert_eq!(alice_state.oracle_feed, FEED);
    assert_eq!(alice_state.open_fee_bps, 10);
    assert_eq!(alice_state.custody_vault, vault_address(&alice_pool));
    assert_eq!(alice_state.lp_mint, lp_mint_address(&alice_pool));

    let mallory_state = test.read::<Pool>(&mallory_pool);
    assert_eq!(mallory_state.authority, MALLORY);
    assert_eq!(mallory_state.pool_id, pool_id);
    assert_eq!(mallory_state.open_fee_bps, 9_999);
    assert_ne!(mallory_state.custody_vault, alice_state.custody_vault);
    assert_ne!(mallory_state.lp_mint, alice_state.lp_mint);
}

/// Mallory cannot create a pool at the address of the pool Alice would
/// create: the program derives the pool's address from the signer, so an
/// instruction that names Alice's address while Mallory signs is refused.
#[test]
fn creator_cannot_take_another_creators_pool_address() {
    let test = &mut new_test();
    add_pool_prerequisites(test);
    add_wallet(test, ALICE);
    add_wallet(test, MALLORY);
    let pool_id = 7;
    let alice_pool = pool_address_for(&ALICE, pool_id);

    test.send(InitializePoolInstruction {
        authority: MALLORY,
        pool_id,
        pool: Some(alice_pool),
        ..default_initialize_pool()
    })
    .fails(ProgramError::InvalidSeeds);
    assert!(
        test.find(alice_pool).is_none(),
        "Mallory created a pool at Alice's address"
    );

    test.send(InitializePoolInstruction {
        authority: ALICE,
        pool_id,
        ..default_initialize_pool()
    })
    .succeeds();
    assert_eq!(test.read::<Pool>(&alice_pool).authority, ALICE);
}

/// One creator can run several pools for the same collateral token and
/// oracle feed by choosing a different pool id for each.
#[test]
fn one_creator_creates_a_second_pool_with_a_different_id() {
    let test = &mut new_test();
    let env = setup(test);
    let second_pool = pool_address_for(&ADMIN, POOL_ID + 1);
    assert_ne!(second_pool, env.pool);

    test.send(InitializePoolInstruction {
        pool_id: POOL_ID + 1,
        open_fee_bps: 25,
        ..default_initialize_pool()
    })
    .succeeds();

    let second_state = test.read::<Pool>(&second_pool);
    assert_eq!(second_state.authority, ADMIN);
    assert_eq!(second_state.pool_id, POOL_ID + 1);
    assert_eq!(second_state.open_fee_bps, 25);
    // The first pool is untouched.
    let first_state = test.read::<Pool>(&env.pool);
    assert_eq!(first_state.pool_id, POOL_ID);
    assert_eq!(first_state.open_fee_bps, 10);
}

/// A creator, a collateral token, an oracle feed and a pool id name one pool.
/// Creating it a second time fails: the System Program refuses to create an
/// account at an address that is already in use. The existing pool is left
/// as it was.
#[test]
fn creating_the_same_pool_twice_fails() {
    let test = &mut new_test();
    let env = setup(test);
    let before = test.find(env.pool).unwrap().data;

    test.send(InitializePoolInstruction {
        open_fee_bps: 9_999,
        ..default_initialize_pool()
    })
    .fails(ProgramError::Custom(SYSTEM_ACCOUNT_ALREADY_IN_USE));

    assert_eq!(
        test.find(env.pool).unwrap().data,
        before,
        "the existing pool was changed"
    );
}

/// Mallory has a pool of her own for the same collateral token and oracle
/// feed, so she is a pool authority, but not of Maria's pool. `collect_fees`
/// on Maria's pool, signed by Mallory, is refused by the `has_one(authority)`
/// check that binds the signer to the pool's stored authority.
#[test]
fn creator_of_one_pool_cannot_collect_another_pools_fees() {
    const MALLORY_COLLATERAL: Address = Address::new_from_array([96; 32]);
    let test = &mut new_test();
    let env = setup(test);
    fund(test, PROVIDER, PROVIDER_COLLATERAL, 100_000 * ONE_USDC);
    add_liquidity(test, &env, 100_000 * ONE_USDC).succeeds();
    fund(test, TRADER, TRADER_COLLATERAL, 1_000 * ONE_USDC);
    open_position(test, &env, 0, 1_000 * ONE_USDC, 5_000 * ONE_USDC).succeeds();
    let fees = test.read::<Pool>(&env.pool).program_fees;
    assert!(fees > 0);

    add_wallet(test, MALLORY);
    test.send(InitializePoolInstruction {
        authority: MALLORY,
        ..default_initialize_pool()
    })
    .succeeds();
    add_token_account(test, MALLORY_COLLATERAL, COLLATERAL_MINT, MALLORY, 0);

    test.send(CollectFeesInstruction {
        authority: MALLORY,
        pool: env.pool,
        oracle_feed: FEED,
        collateral_mint: COLLATERAL_MINT,
        custody_vault: env.custody_vault,
        authority_collateral: MALLORY_COLLATERAL,
    })
    .fails(ProgramError::from(quasar_lang::error::Error::HasOne));
    assert_eq!(test.read::<Pool>(&env.pool).program_fees, fees);
    expect(test).has_tokens(MALLORY_COLLATERAL, 0);
}

#[test]
fn add_liquidity_deposits_and_mints_shares() {
    let test = &mut new_test();
    let env = setup(test);
    fund(test, PROVIDER, PROVIDER_COLLATERAL, 10_000 * ONE_USDC);

    add_liquidity(test, &env, 10_000 * ONE_USDC).succeeds();
    expect(test)
        // The vault holds the deposit and the provider received shares
        // (minus the withheld minimum liquidity).
        .has_tokens(env.custody_vault, 10_000 * ONE_USDC)
        .has_tokens(PROVIDER_LP, 10_000 * ONE_USDC - 1_000);
}

/// The first deposit must exceed the 1_000 withheld minimum: one minor unit
/// short is refused, and one over mints a single share.
#[test]
fn first_deposit_below_minimum_fails() {
    let test = &mut new_test();
    let env = setup(test);
    fund(test, PROVIDER, PROVIDER_COLLATERAL, 10_000);
    add_liquidity(test, &env, 999).fails(ProgramError::Custom(error::DEPOSIT_TOO_SMALL));
    add_liquidity(test, &env, 1_001).succeeds();
    expect(test).has_tokens(PROVIDER_LP, 1);
}

#[test]
fn remove_liquidity_round_trip_returns_the_deposit_less_the_minimum() {
    let test = &mut new_test();
    let env = setup(test);
    fund(test, PROVIDER, PROVIDER_COLLATERAL, 10_000 * ONE_USDC);
    add_liquidity(test, &env, 10_000 * ONE_USDC).succeeds();

    let shares = test.tokens(PROVIDER_LP);
    remove_liquidity(test, &env, shares).succeeds();
    expect(test)
        // Even the sole provider leaves the withheld minimum behind: those
        // 1_000 shares belong to nobody, and their 1_000 stays in the vault.
        .has_tokens(PROVIDER_COLLATERAL, 10_000 * ONE_USDC - 1_000)
        .has_tokens(env.custody_vault, 1_000);

    // The next deposit is priced against the minimum's slice rather than
    // bootstrapped: 5_000 * (0 + 1_000) / 1_000 = 5_000 shares.
    add_liquidity(test, &env, 5_000).succeeds();
    expect(test).has_tokens(PROVIDER_LP, 5_000);
}

/// First-depositor share inflation without a donation. Tokens sent straight to
/// the vault move nothing, because shares are priced against `liquidity`, but
/// `liquidity` grows with every funding payment and trader loss, and a
/// provider can also be the pool's only trader. The attacker opens the pool
/// with 1 share, pays funding on a small long of their own until `liquidity`
/// is large, and waits for a deposit. The withheld minimum counts as shares in
/// both directions, so the attacker's share is 1 of 1_001 and what they paid
/// in is spread across shares nobody can redeem.
#[test]
fn inflating_liquidity_through_own_trades_does_not_pay() {
    let test = &mut new_test();
    // The steepest rate a pool may have, held for ten years.
    let env = setup_with_funding(test, MAX_FUNDING_RATE_PER_SECOND);
    fund(test, PROVIDER, PROVIDER_COLLATERAL, 1_001);
    add_liquidity(test, &env, 1_001).succeeds();
    expect(test).has_tokens(PROVIDER_LP, 1);

    // The attacker's trading key: a 1_000 long, heavily collateralized.
    fund(test, TRADER, TRADER_COLLATERAL, 2_000 * ONE_USDC);
    open_position(test, &env, 0, 2_000 * ONE_USDC, 1_000).succeeds();
    let ten_years_slots = TEN_YEARS as u64 * SLOTS_PER_SECOND;
    set_clock_at(test, ten_years_slots, TEN_YEARS);
    set_feed_at_slot(test, dollars(100), ten_years_slots, 0);
    close_position(test, &env).succeeds();
    // Spent: the 1_001 deposit, the funding, and a 1-unit fee each way. All
    // but the two fees is now `liquidity`.
    let attacker_spent = 1_001 + 2_000 * ONE_USDC - test.tokens(TRADER_COLLATERAL);
    let pumped_liquidity = attacker_spent - 2;
    assert!(pumped_liquidity > 50 * 1_001);

    // Just under twice the pumped liquidity: dividing by the bare supply of 1
    // would mint a single share, and the attacker's share would redeem half.
    let victim_deposit = 2 * pumped_liquidity - 1;
    fund(test, VICTIM, VICTIM_COLLATERAL, victim_deposit);
    test.send(AddLiquidityInstruction {
        provider: VICTIM,
        oracle_feed: FEED,
        collateral_mint: COLLATERAL_MINT,
        custody_vault: env.custody_vault,
        provider_collateral: VICTIM_COLLATERAL,
        provider_lp: VICTIM_LP,
        amount: victim_deposit,
        minimum_shares_out: 0,
    })
    .succeeds();
    let victim_shares = test.tokens(VICTIM_LP);

    remove_liquidity(test, &env, 1).succeeds();
    let attacker_back = test.tokens(PROVIDER_COLLATERAL);
    assert!(
        attacker_back * 100 < attacker_spent,
        "attacker spent {attacker_spent} and got back {attacker_back}"
    );

    test.send(RemoveLiquidityInstruction {
        provider: VICTIM,
        oracle_feed: FEED,
        collateral_mint: COLLATERAL_MINT,
        custody_vault: env.custody_vault,
        provider_collateral: VICTIM_COLLATERAL,
        provider_lp: VICTIM_LP,
        shares: victim_shares,
        minimum_amount_out: 0,
    })
    .succeeds();
    let victim_back = test.tokens(VICTIM_COLLATERAL);
    assert!(
        victim_back * 1_000 >= victim_deposit * 999,
        "victim deposited {victim_deposit} and got back {victim_back}"
    );
}

#[test]
fn open_long_position_creates_the_position() {
    let test = &mut new_test();
    let env = setup(test);
    fund(test, PROVIDER, PROVIDER_COLLATERAL, 100_000 * ONE_USDC);
    add_liquidity(test, &env, 100_000 * ONE_USDC).succeeds();

    fund(test, TRADER, TRADER_COLLATERAL, 1_000 * ONE_USDC);
    open_position(test, &env, 0, 1_000 * ONE_USDC, 5_000 * ONE_USDC).succeeds();

    let position = position_address(&env.pool, &TRADER);
    assert!(test.find(position).is_some());
}

/// A cluster restart passes hours of wall-clock time in zero slots, so a
/// price published before the halt can still look fresh by slot count. With
/// leverage a stale price is amplified into a market-wide equity error, so
/// the pool must refuse it until the publisher posts again.
#[test]
fn open_rejects_price_from_before_a_restart() {
    let test = &mut new_test();
    let env = setup(test);
    fund(test, PROVIDER, PROVIDER_COLLATERAL, 100_000 * ONE_USDC);
    add_liquidity(test, &env, 100_000 * ONE_USDC).succeeds();
    fund(test, TRADER, TRADER_COLLATERAL, 1_000 * ONE_USDC);

    // The feed sits at slot 5, fresh by the 150-slot staleness bound, but the
    // cluster restarted at slot 7: only the restart check can catch the
    // pre-halt price.
    set_clock_at(test, 10, 0);
    set_feed_at_slot(test, dollars(100), 5, 0);
    set_last_restart_slot(test, 7);
    open_position(test, &env, 0, 1_000 * ONE_USDC, 5_000 * ONE_USDC)
        .fails(ProgramError::Custom(error::PRICE_PREDATES_RESTART));

    // Publishing after the restart (slot 10) reopens the pool.
    set_feed_at_slot(test, dollars(100), 10, 0);
    open_position(test, &env, 0, 1_000 * ONE_USDC, 5_000 * ONE_USDC).succeeds();
}

/// The pool records the program that owns its feed at creation and refuses a
/// price from a feed account owned by any other program, however well its
/// bytes decode. The feed is swapped for a byte-identical copy owned by an
/// unrelated program, and the refusal is by the owner alone: the same bytes
/// owned by the recorded program again are accepted.
#[test]
fn open_rejects_price_feed_from_another_program() {
    let test = &mut new_test();
    let env = setup(test);
    fund(test, PROVIDER, PROVIDER_COLLATERAL, 100_000 * ONE_USDC);
    add_liquidity(test, &env, 100_000 * ONE_USDC).succeeds();
    fund(test, TRADER, TRADER_COLLATERAL, 1_000 * ONE_USDC);

    set_feed_owned_by(test, OTHER_PROGRAM, dollars(100), SLOT, 0);
    open_position(test, &env, SIDE_LONG, 1_000 * ONE_USDC, 5_000 * ONE_USDC)
        .fails(ProgramError::Custom(error::PRICE_FEED_NOT_FROM_ORACLE));

    set_feed(test, dollars(100), 0);
    open_position(test, &env, SIDE_LONG, 1_000 * ONE_USDC, 5_000 * ONE_USDC).succeeds();
}

#[test]
fn close_long_in_profit_pays_collateral_plus_pnl_minus_fees() {
    let test = &mut new_test();
    let env = setup(test);
    fund(test, PROVIDER, PROVIDER_COLLATERAL, 100_000 * ONE_USDC);
    add_liquidity(test, &env, 100_000 * ONE_USDC).succeeds();

    fund(test, TRADER, TRADER_COLLATERAL, 1_000 * ONE_USDC);
    let size = 5_000 * ONE_USDC;
    open_position(test, &env, 0, 1_000 * ONE_USDC, size).succeeds();

    // Price rises 20%: a $5,000 long earns $1,000, paid once the warm-up has
    // passed.
    pass_warmup(test);
    set_feed(test, dollars(120), 0);

    let open_fee = size / 1_000;
    let close_fee = size / 1_000;
    let net_collateral = 1_000 * ONE_USDC - open_fee;
    let profit = size / 5;
    let expected = net_collateral + profit - close_fee;
    close_position(test, &env).succeeds();
    expect(test).has_tokens(TRADER_COLLATERAL, expected);
}

#[test]
fn open_rejects_position_below_initial_margin() {
    let test = &mut new_test();
    let env = setup(test);
    fund(test, PROVIDER, PROVIDER_COLLATERAL, 100_000 * ONE_USDC);
    add_liquidity(test, &env, 100_000 * ONE_USDC).succeeds();
    fund(test, TRADER, TRADER_COLLATERAL, 2_000 * ONE_USDC);

    // The initial margin is 10% of notional. 1,000 USDC of collateral less
    // the 11 USDC open fee leaves 989 USDC, short of the 1,100 USDC an 11,000
    // USDC position needs.
    open_position(test, &env, SIDE_LONG, 1_000 * ONE_USDC, 11_000 * ONE_USDC)
        .fails(ProgramError::Custom(error::INITIAL_MARGIN_NOT_MET));

    // A 10,000 USDC position needs 1,000 USDC net of its 10 USDC open fee.
    // One minor unit short of 1,010 USDC is refused, and exactly 1,010 USDC
    // opens at 10x.
    let size = 10_000 * ONE_USDC;
    let exact_collateral = 1_010 * ONE_USDC;
    open_position(test, &env, SIDE_LONG, exact_collateral - 1, size)
        .fails(ProgramError::Custom(error::INITIAL_MARGIN_NOT_MET));
    open_position(test, &env, SIDE_LONG, exact_collateral, size).succeeds();
    assert_eq!(test.read::<Pool>(&env.pool).total_collateral, size / 10);
}

#[test]
fn liquidate_underwater_long_pays_the_liquidator_and_closes() {
    let test = &mut new_test();
    let env = setup(test);
    fund(test, PROVIDER, PROVIDER_COLLATERAL, 100_000 * ONE_USDC);
    add_liquidity(test, &env, 100_000 * ONE_USDC).succeeds();

    fund(test, TRADER, TRADER_COLLATERAL, 1_100 * ONE_USDC);
    let size = 10_000 * ONE_USDC;
    open_position(test, &env, 0, 1_100 * ONE_USDC, size).succeeds();

    // Price falls 9%: a $10,000 long loses $900, dropping below maintenance.
    set_feed(test, dollars(91), 0);
    add_wallet(test, LIQUIDATOR);

    let position = position_address(&env.pool, &TRADER);
    test.send(LiquidatePositionInstruction {
        liquidator: LIQUIDATOR,
        owner: TRADER,
        oracle_feed: FEED,
        collateral_mint: COLLATERAL_MINT,
        custody_vault: env.custody_vault,
        trader_collateral: TRADER_COLLATERAL,
        liquidator_collateral: LIQUIDATOR_COLLATERAL,
    })
    .succeeds();
    expect(test).is_closed(position);

    assert!(
        test.tokens(LIQUIDATOR_COLLATERAL) > 0,
        "liquidator should earn the liquidation fee"
    );
}

/// A liquidation charges the close fee before it pays anyone.
///
/// Mallory (`TRADER`) opens a 10,000 USDC long with 1,100 USDC, of which 10 is the open
/// fee. The price falls 9%, the position loses 900 USDC, and 190 USDC of
/// equity is left: below the 500 USDC maintenance margin, so anyone can
/// liquidate it. Closing it herself would cost Mallory the 10 USDC close
/// fee. If a liquidation charged no close fee she would liquidate it from a
/// second wallet of hers (`LIQUIDATOR`), collect the 100 USDC reward there and the other 90
/// as her refund, and the pool would earn nothing from the position ending.
///
/// The 190 USDC is split close fee first: 10 to the pool's fees, 100 to the
/// liquidator, 80 back to the trader. Her two wallets together receive 180.
#[test]
fn liquidation_charges_the_close_fee_first() {
    let test = &mut new_test();
    let env = setup(test);
    fund(test, PROVIDER, PROVIDER_COLLATERAL, 100_000 * ONE_USDC);
    add_liquidity(test, &env, 100_000 * ONE_USDC).succeeds();

    fund(test, TRADER, TRADER_COLLATERAL, 1_100 * ONE_USDC);
    open_position(test, &env, 0, 1_100 * ONE_USDC, 10_000 * ONE_USDC).succeeds();
    set_feed(test, dollars(91), 0);
    add_wallet(test, LIQUIDATOR);

    let pool_before = test.read::<Pool>(&env.pool);
    let fees_before = pool_before.insurance_fund + pool_before.program_fees;
    liquidate(test, &env).succeeds();

    let pool_after = test.read::<Pool>(&env.pool);
    let fees_after = pool_after.insurance_fund + pool_after.program_fees;
    assert_eq!(
        fees_after - fees_before,
        10 * ONE_USDC,
        "the pool collects the close fee"
    );
    assert_eq!(
        test.tokens(LIQUIDATOR_COLLATERAL),
        100 * ONE_USDC,
        "the liquidator's reward"
    );
    assert_eq!(
        test.tokens(TRADER_COLLATERAL),
        80 * ONE_USDC,
        "the trader's refund"
    );
}

/// What is left of a liquidated position after the liquidator's fee belongs to
/// the trader. The liquidator names the account it is paid into, so the
/// program has to check that account is the trader's: a liquidator who names
/// a token account of their own would otherwise collect the refund as well as
/// the fee.
#[test]
fn liquidation_refund_must_go_to_the_position_owner() {
    let test = &mut new_test();
    let env = setup(test);
    fund(test, PROVIDER, PROVIDER_COLLATERAL, 100_000 * ONE_USDC);
    add_liquidity(test, &env, 100_000 * ONE_USDC).succeeds();

    let collateral = 1_100 * ONE_USDC;
    let size = 10_000 * ONE_USDC;
    fund(test, TRADER, TRADER_COLLATERAL, collateral);
    open_position(test, &env, 0, collateral, size).succeeds();

    // Price falls 9%: the long loses $900 of its $1,090 net collateral, which
    // leaves $190 of equity, below the $455 maintenance requirement. The
    // close fee takes $10 (0.1% of the $10,000 size), the liquidator's fee
    // is 1% of the size, and the other $80 is the trader's.
    set_feed(test, dollars(91), 0);
    let fee = 100 * ONE_USDC;
    let refund = 80 * ONE_USDC;
    let position = position_address(&env.pool, &TRADER);

    // The liquidator names a second token account of their own as the
    // trader's refund account.
    fund(test, LIQUIDATOR, LIQUIDATOR_SECOND_COLLATERAL, 0);
    let stolen = test.send(LiquidatePositionInstruction {
        liquidator: LIQUIDATOR,
        owner: TRADER,
        oracle_feed: FEED,
        collateral_mint: COLLATERAL_MINT,
        custody_vault: env.custody_vault,
        trader_collateral: LIQUIDATOR_SECOND_COLLATERAL,
        liquidator_collateral: LIQUIDATOR_COLLATERAL,
    });
    assert!(
        !stolen.is_ok(),
        "the liquidator took the trader's refund: {} of {refund} landed in their own account",
        test.tokens(LIQUIDATOR_SECOND_COLLATERAL),
    );
    // Quasar 0.2.0's `token(..)` constraint names which key it rejected: the
    // account's owner here, its mint below.
    stolen.fails(TokenCheckError::Authority);
    assert_eq!(test.tokens(LIQUIDATOR_SECOND_COLLATERAL), 0);
    assert!(test.find(position).is_some());

    // The trader's own account for another mint is refused as well.
    let other_mint = Address::new_from_array([22; 32]);
    let trader_other_mint_account = Address::new_from_array([23; 32]);
    add_mint(test, other_mint, ADMIN, 6);
    add_token_account(test, trader_other_mint_account, other_mint, TRADER, 0);
    test.send(LiquidatePositionInstruction {
        liquidator: LIQUIDATOR,
        owner: TRADER,
        oracle_feed: FEED,
        collateral_mint: COLLATERAL_MINT,
        custody_vault: env.custody_vault,
        trader_collateral: trader_other_mint_account,
        liquidator_collateral: LIQUIDATOR_COLLATERAL,
    })
    .fails(TokenCheckError::Mint);

    // Named honestly, the liquidation pays the fee to the liquidator and the
    // rest to the trader.
    liquidate(test, &env).succeeds();
    expect(test).is_closed(position);
    assert_eq!(test.tokens(LIQUIDATOR_COLLATERAL), fee);
    assert_eq!(test.tokens(TRADER_COLLATERAL), refund);
    assert_vault_matches_ledger(test, &env);
}

#[test]
fn collect_fees_sweeps_the_open_fee_to_the_admin() {
    let test = &mut new_test();
    let env = setup(test);
    fund(test, PROVIDER, PROVIDER_COLLATERAL, 100_000 * ONE_USDC);
    add_liquidity(test, &env, 100_000 * ONE_USDC).succeeds();
    fund(test, TRADER, TRADER_COLLATERAL, 1_000 * ONE_USDC);
    let size = 5_000 * ONE_USDC;
    open_position(test, &env, 0, 1_000 * ONE_USDC, size).succeeds();

    test.send(CollectFeesInstruction {
        authority: ADMIN,
        pool: env.pool,
        oracle_feed: FEED,
        collateral_mint: COLLATERAL_MINT,
        custody_vault: env.custody_vault,
        authority_collateral: ADMIN_COLLATERAL,
    })
    .succeeds();
    expect(test)
        // The program's half of the open fee (0.1% of notional) was swept to the
        // admin; the other half is in the insurance fund.
        .has_tokens(ADMIN_COLLATERAL, size / 1_000 / 2);
    let pool = test.read::<Pool>(&env.pool);
    assert_eq!(pool.program_fees, 0);
    assert_eq!(pool.insurance_fund, size / 1_000 / 2);
}

/// Funding is quoted per second of wall-clock time, so slots passing without
/// the clock moving charge nothing. A million extra slots halfway through the
/// window, as a much shorter slot would produce, leave the funding unchanged.
///
/// Both halves hold the same position for the same seconds at the same price,
/// so they must pay the same funding; only the second sees the extra slots.
#[test]
fn funding_follows_seconds_not_slots() {
    let test = &mut new_test();
    let rate = MAX_FUNDING_RATE_PER_SECOND;
    let window = 2_000;
    let size = 5_000 * ONE_USDC;
    let collateral = 1_000 * ONE_USDC;
    let fees = 2 * (size / 1_000); // open and close, 0.1% of notional each
    let window_slots = window as u64 * SLOTS_PER_SECOND;
    let extra_slots = 1_000_000;

    let env = setup_with_funding(test, rate);
    fund(test, PROVIDER, PROVIDER_COLLATERAL, 100_000 * ONE_USDC);
    add_liquidity(test, &env, 100_000 * ONE_USDC).succeeds();
    fund(test, TRADER, TRADER_COLLATERAL, 10_000 * ONE_USDC);

    // Two windows at the network's slot pace.
    let before_flat = test.tokens(TRADER_COLLATERAL);
    open_position(test, &env, 0, collateral, size).succeeds();
    set_clock_at(test, 2 * window_slots, 2 * window);
    set_feed_at_slot(test, dollars(100), 2 * window_slots, 0);
    close_position(test, &env).succeeds();
    let flat = (before_flat - test.tokens(TRADER_COLLATERAL)) - fees;

    // Two more windows, with a million extra slots passing at the midpoint
    // while the clock stands still.
    let before_extra = test.tokens(TRADER_COLLATERAL);
    open_position(test, &env, 0, collateral, size).succeeds();
    set_clock_at(test, 3 * window_slots + extra_slots, 3 * window);
    set_clock_at(test, 4 * window_slots + extra_slots, 4 * window);
    set_feed_at_slot(test, dollars(100), 4 * window_slots + extra_slots, 0);
    close_position(test, &env).succeeds();
    let with_extra_slots = (before_extra - test.tokens(TRADER_COLLATERAL)) - fees;

    // The flat run paid exactly the funding for the seconds it was open.
    assert_eq!(
        flat,
        size * MAX_FUNDING_RATE_PER_SECOND * (2 * window) as u64 / FUNDING_PRECISION
    );
    assert_eq!(with_extra_slots, flat);
}

#[test]
fn initialize_pool_rejects_funding_rate_above_the_maximum() {
    let test = &mut new_test();
    // The rate is fixed at creation, so this is the only place it is checked.
    add_pool_prerequisites(test);
    init_pool_with_funding(test, 500, 10, MAX_FUNDING_RATE_PER_SECOND + 1)
        .fails(ProgramError::Custom(error::INVALID_PARAMETER));
    init_pool_with_funding(test, 500, 10, MAX_FUNDING_RATE_PER_SECOND).succeeds();
}

/// The pool operator trading against their own pool. The lighter side of open
/// interest is paid funding out of `liquidity`, so an operator who could raise
/// the rate at will could open a small position on the lighter side, raise the
/// rate, and close it to take the liquidity providers' deposits. The rate is
/// fixed when the pool is created and capped, so a wallet the operator
/// controls earns exactly what any trader on that side would: at most the
/// maximum rate, here just under 0.1% of the position's size over an hour.
#[test]
fn operator_on_the_lighter_side_earns_only_the_fixed_rate() {
    let test = &mut new_test();
    let env = setup_with_funding(test, MAX_FUNDING_RATE_PER_SECOND);
    fund(test, PROVIDER, PROVIDER_COLLATERAL, 100_000 * ONE_USDC);
    add_liquidity(test, &env, 100_000 * ONE_USDC).succeeds();

    // Longs are the heavier side, so they pay and shorts are paid.
    fund(test, TRADER, TRADER_COLLATERAL, 2_000 * ONE_USDC);
    open_position(test, &env, SIDE_LONG, 2_000 * ONE_USDC, 10_000 * ONE_USDC).succeeds();

    let collateral = 200 * ONE_USDC;
    let size = 1_000 * ONE_USDC;
    fund(test, OPERATOR_WALLET, OPERATOR_COLLATERAL, collateral);
    test.send(OpenPositionInstruction {
        owner: OPERATOR_WALLET,
        oracle_feed: FEED,
        collateral_mint: COLLATERAL_MINT,
        custody_vault: env.custody_vault,
        trader_collateral: OPERATOR_COLLATERAL,
        side: SIDE_SHORT,
        collateral_amount: collateral,
        size,
        acceptable_price: 0,
    })
    .succeeds();

    let one_hour = 3_600;
    let one_hour_slots = one_hour as u64 * SLOTS_PER_SECOND;
    set_clock_at(test, one_hour_slots, one_hour);
    set_feed_at_slot(test, dollars(100), one_hour_slots, 0);
    test.send(ClosePositionInstruction {
        owner: OPERATOR_WALLET,
        oracle_feed: FEED,
        collateral_mint: COLLATERAL_MINT,
        custody_vault: env.custody_vault,
        trader_collateral: OPERATOR_COLLATERAL,
        minimum_payout: 0,
    })
    .succeeds();

    let fees = 2 * (size / 1_000); // open and close, 0.1% of notional each
    let funding_received = test.tokens(OPERATOR_COLLATERAL) - (collateral - fees);
    let expected = size * MAX_FUNDING_RATE_PER_SECOND * one_hour as u64 / FUNDING_PRECISION;
    assert_eq!(funding_received, expected);
    assert!(
        funding_received * 1_000 < size,
        "under 0.1% of size in an hour"
    );
}

#[test]
fn wide_oracle_confidence_is_rejected() {
    let test = &mut new_test();
    let env = setup(test);
    fund(test, PROVIDER, PROVIDER_COLLATERAL, 100_000 * ONE_USDC);
    add_liquidity(test, &env, 100_000 * ONE_USDC).succeeds();
    fund(test, TRADER, TRADER_COLLATERAL, 1_000 * ONE_USDC);

    // The pool tolerates a 1% confidence band (max_confidence_bps = 100). Widen
    // the feed's band to 2% of the price and the open must be rejected.
    set_feed(test, dollars(100), dollars(2) as u64);
    open_position(test, &env, 0, 1_000 * ONE_USDC, 5_000 * ONE_USDC)
        .fails(ProgramError::Custom(error::ORACLE_CONFIDENCE_TOO_WIDE));
}

/// Nothing is set aside to back a position's profit, so a position can open
/// against a pool that could not pay its full winnings: here a $10,000 long
/// against $6,000 of liquidity.
#[test]
fn open_allowed_without_full_backing() {
    let test = &mut new_test();
    let env = setup(test);
    fund(test, PROVIDER, PROVIDER_COLLATERAL, 6_000 * ONE_USDC);
    add_liquidity(test, &env, 6_000 * ONE_USDC).succeeds();
    fund(test, TRADER, TRADER_COLLATERAL, 1_100 * ONE_USDC);
    let size = 10_000 * ONE_USDC;
    open_position(test, &env, SIDE_LONG, 1_100 * ONE_USDC, size).succeeds();

    let pool = test.read::<Pool>(&env.pool);
    assert_eq!(pool.long_size, size as u128);
    assert_eq!(pool.liquidity, 6_000 * ONE_USDC);
    assert_vault_matches_ledger(test, &env);
}

#[test]
fn profit_runs_uncapped_when_backed() {
    let test = &mut new_test();
    let env = setup(test);
    fund(test, PROVIDER, PROVIDER_COLLATERAL, 100_000 * ONE_USDC);
    add_liquidity(test, &env, 100_000 * ONE_USDC).succeeds();

    let collateral = 2_000 * ONE_USDC;
    let size = 5_000 * ONE_USDC;
    fund(test, TRADER, TRADER_COLLATERAL, collateral);
    open_position(test, &env, SIDE_LONG, collateral, size).succeeds();

    // Price triples, so the long's profit is twice its size. A move this
    // large is far outside the price band, so the average has to catch up
    // before the position can close: one update records $300, and a second a
    // full window later credits that window to $300, replacing the average.
    // That also passes the warm-up. The $100,000 pool backs the whole $10,000
    // profit, so it is paid in full.
    set_feed(test, dollars(300), 0);
    update_average_after(test, &env, 0, dollars(300)).succeeds();
    update_average_after(test, &env, PRICE_AVERAGE_WINDOW_SECONDS, dollars(300)).succeeds();

    let open_fee = size / 1_000;
    let close_fee = size / 1_000;
    let net_collateral = collateral - open_fee;
    let profit = 2 * size;
    close_position(test, &env).succeeds();
    expect(test).has_tokens(TRADER_COLLATERAL, net_collateral + profit - close_fee);
    assert_eq!(
        test.read::<Pool>(&env.pool).liquidity,
        100_000 * ONE_USDC - profit
    );
    assert_vault_matches_ledger(test, &env);
}

#[test]
fn haircut_applies_to_profit_net_of_funding_charge() {
    let test = &mut new_test();
    let env = setup_with(
        test,
        InitializePoolInstruction {
            funding_rate_per_second: 200,
            insurance_fee_bps: 0,
            ..default_initialize_pool()
        },
    );
    fund(test, PROVIDER, PROVIDER_COLLATERAL, 250 * ONE_USDC);
    add_liquidity(test, &env, 250 * ONE_USDC).succeeds();
    let collateral = 1_000 * ONE_USDC;
    let size = 5_000 * ONE_USDC;
    fund(test, TRADER, TRADER_COLLATERAL, collateral);
    open_position(test, &env, SIDE_LONG, collateral, size).succeeds();
    let slot = 1_000 * SLOTS_PER_SECOND;
    set_clock_at(test, slot, 1_000);
    set_feed_at_slot(test, dollars(110), slot, 0);

    // The long earns 500 USDC and owes 1 USDC in funding. The 250 USDC
    // backing covers half the aggregate price profit. Pay half of 499.
    let paid = 249_500_000;
    let payout = collateral - 2 * (size / 1_000) + paid;
    close_position(test, &env).succeeds();
    expect(test).has_tokens(TRADER_COLLATERAL, payout);
    assert_eq!(
        test.read::<Pool>(&env.pool).liquidity,
        250 * ONE_USDC - paid
    );
    assert_vault_matches_ledger(test, &env);
}

/// Two longs are owed $1,800 of profit between them, and the pool holds only
/// $900 to pay it with, so each is paid half of their profit: the first to
/// close is paid half of theirs, and the second, closing against what is left,
/// is paid half of theirs too.
#[test]
fn haircut_scales_profit_when_pool_stressed() {
    let test = &mut new_test();
    // No fee goes to the insurance fund here, so the only backing is the $900
    // of liquidity and the first close adds nothing to it.
    let env = setup_with(
        test,
        InitializePoolInstruction {
            insurance_fee_bps: 0,
            ..default_initialize_pool()
        },
    );
    fund(test, PROVIDER, PROVIDER_COLLATERAL, 900 * ONE_USDC);
    add_liquidity(test, &env, 900 * ONE_USDC).succeeds();

    let first_collateral = 1_000 * ONE_USDC;
    let first_size = 6_000 * ONE_USDC;
    fund(test, TRADER, TRADER_COLLATERAL, first_collateral);
    open_position(test, &env, SIDE_LONG, first_collateral, first_size).succeeds();
    let second_collateral = 800 * ONE_USDC;
    let second_size = 4_000 * ONE_USDC;
    fund(
        test,
        SECOND_TRADER,
        SECOND_TRADER_COLLATERAL,
        second_collateral,
    );
    open_position_for(
        test,
        &env,
        SECOND_TRADER,
        SECOND_TRADER_COLLATERAL,
        SIDE_LONG,
        second_collateral,
        second_size,
    )
    .succeeds();

    // At $118 the first long is up $1,080 and the second $720: $1,800 owed
    // against $900 of backing, so h = 900 / 1,800 = 0.5.
    pass_warmup(test);
    set_feed(test, dollars(118), 0);
    let half = HAIRCUT_PRECISION / 2;
    let first_paid = (first_size * 18 / 100) * half / HAIRCUT_PRECISION;
    assert_eq!(first_paid, 540 * ONE_USDC);
    close_position(test, &env).succeeds();
    expect(test).has_tokens(
        TRADER_COLLATERAL,
        first_collateral - first_size / 1_000 + first_paid - first_size / 1_000,
    );
    // The $540 withheld from the first long stays with the providers.
    assert_eq!(test.read::<Pool>(&env.pool).liquidity, 360 * ONE_USDC);

    // The second long is now owed $720 against $360: h is still 0.5.
    let second_paid = (second_size * 18 / 100) * half / HAIRCUT_PRECISION;
    assert_eq!(second_paid, 360 * ONE_USDC);
    close_position_for(test, &env, SECOND_TRADER, SECOND_TRADER_COLLATERAL).succeeds();
    expect(test).has_tokens(
        SECOND_TRADER_COLLATERAL,
        second_collateral - second_size / 1_000 + second_paid - second_size / 1_000,
    );
    assert_eq!(test.read::<Pool>(&env.pool).liquidity, 0);
    assert_vault_matches_ledger(test, &env);
}

/// Alice's long is up $1,000 while Bob's short, still open and healthy, is
/// down $900, so traders are owed only $100 in aggregate, and the pool's
/// backing is $300. Sized against the $100 alone the haircut would be one and
/// Alice's $1,000 would exceed the backing; it is sized against her $1,000
/// instead, so she is paid exactly the $300 and the close goes through. Bob's
/// later close settles his loss into the pool in full.
#[test]
fn winner_offset_by_open_loser_is_paid_not_refused() {
    let test = &mut new_test();
    let env = setup(test);
    // $290.50 of liquidity plus the $9.50 the two open fees put in the
    // insurance fund is $300 of backing.
    fund(test, PROVIDER, PROVIDER_COLLATERAL, 290_500_000);
    add_liquidity(test, &env, 290_500_000).succeeds();

    let alice_collateral = 1_100 * ONE_USDC;
    let alice_size = 10_000 * ONE_USDC;
    fund(test, TRADER, TRADER_COLLATERAL, alice_collateral);
    open_position(test, &env, SIDE_LONG, alice_collateral, alice_size).succeeds();
    let bob_collateral = 2_000 * ONE_USDC;
    let bob_size = 9_000 * ONE_USDC;
    fund(
        test,
        SECOND_TRADER,
        SECOND_TRADER_COLLATERAL,
        bob_collateral,
    );
    open_position_for(
        test,
        &env,
        SECOND_TRADER,
        SECOND_TRADER_COLLATERAL,
        SIDE_SHORT,
        bob_collateral,
        bob_size,
    )
    .succeeds();
    let pool = test.read::<Pool>(&env.pool);
    assert_eq!(pool.liquidity + pool.insurance_fund, 300 * ONE_USDC);

    // At $110 Alice is up $1,000 and Bob down $900: h = 300 / 1,000 = 0.3.
    pass_warmup(test);
    set_feed(test, dollars(110), 0);
    let alice_paid = 1_000 * ONE_USDC * (3 * HAIRCUT_PRECISION / 10) / HAIRCUT_PRECISION;
    assert_eq!(alice_paid, 300 * ONE_USDC);
    let alice_fee = alice_size / 1_000;
    close_position(test, &env).succeeds();
    expect(test).has_tokens(
        TRADER_COLLATERAL,
        alice_collateral - alice_fee + alice_paid - alice_fee,
    );
    // The whole backing was paid out; the fund then took half of Alice's
    // close fee.
    let pool = test.read::<Pool>(&env.pool);
    assert_eq!(pool.liquidity, 0);
    assert_eq!(pool.insurance_fund, alice_fee / 2);
    assert_vault_matches_ledger(test, &env);

    // Bob closes at the same price, losing $900 into the pool.
    let bob_fee = bob_size / 1_000;
    let bob_loss = 900 * ONE_USDC;
    close_position_for(test, &env, SECOND_TRADER, SECOND_TRADER_COLLATERAL).succeeds();
    expect(test).has_tokens(
        SECOND_TRADER_COLLATERAL,
        bob_collateral - bob_fee - bob_loss - bob_fee,
    );
    let pool = test.read::<Pool>(&env.pool);
    assert_eq!(pool.liquidity, bob_loss);
    assert_eq!(pool.insurance_fund, (alice_fee + bob_fee) / 2);
    assert_eq!(pool.total_collateral, 0);
    assert_vault_matches_ledger(test, &env);
}

// The book the funding-owed tests trade: Alice's (`TRADER`) 100,000 long on
// 20,000 of collateral and Bob's (`SECOND_TRADER`) 150,000 short on 50,000.
// Shorts are the heavier side, so Bob pays funding and the pool owes Alice
// funding for every second the book is open.
const ALICE_COLLATERAL: u64 = 20_000 * ONE_USDC;
const ALICE_SIZE: u64 = 100_000 * ONE_USDC;
const BOB_COLLATERAL: u64 = 50_000 * ONE_USDC;
const BOB_SIZE: u64 = 150_000 * ONE_USDC;
// How long the book is open at the maximum funding rate.
const FUNDING_OWED_SECONDS: i64 = 60;

/// Open the book against `liquidity`, let `FUNDING_OWED_SECONDS` pass, which
/// also passes the warm-up, and move the price to $112, inside the band:
/// Alice is up $12,000 and Bob down $18,000, far above maintenance.
fn open_book_owing_alice_funding(test: &mut Test, liquidity: u64) -> Env {
    let env = setup_with_funding(test, MAX_FUNDING_RATE_PER_SECOND);
    fund(test, PROVIDER, PROVIDER_COLLATERAL, liquidity);
    add_liquidity(test, &env, liquidity).succeeds();
    fund(test, TRADER, TRADER_COLLATERAL, ALICE_COLLATERAL);
    open_position(test, &env, SIDE_LONG, ALICE_COLLATERAL, ALICE_SIZE).succeeds();
    fund(
        test,
        SECOND_TRADER,
        SECOND_TRADER_COLLATERAL,
        BOB_COLLATERAL,
    );
    open_position_for(
        test,
        &env,
        SECOND_TRADER,
        SECOND_TRADER_COLLATERAL,
        SIDE_SHORT,
        BOB_COLLATERAL,
        BOB_SIZE,
    )
    .succeeds();
    assert_eq!(test.read::<Pool>(&env.pool).cumulative_funding, 0);

    let slot = FUNDING_OWED_SECONDS as u64 * SLOTS_PER_SECOND;
    set_clock_at(test, slot, FUNDING_OWED_SECONDS);
    set_feed_at_slot(test, dollars(112), slot, 0);
    env
}

/// The funding index once the book has been open `FUNDING_OWED_SECONDS`: it
/// falls, because shorts are the heavier side.
fn funding_index_after_book_opens() -> i128 {
    -(MAX_FUNDING_RATE_PER_SECOND as i128) * FUNDING_OWED_SECONDS as i128
}

/// Alice is up $12,000 and the pool also owes her $1.662 of funding, against
/// $10,125 of backing, while Bob's open loss offsets her in the aggregate.
/// Funding owed to her is junior, like her profit, so the haircut is sized
/// against her whole claim of $12,001.662 and she is paid that fraction of
/// it: within the backing, so the close goes through and her collateral comes
/// back. Bob's later close settles his loss and the funding he owes in full.
#[test]
fn winner_owed_funding_in_stressed_pool_is_paid_not_refused() {
    let test = &mut new_test();
    let env = open_book_owing_alice_funding(test, 10_000 * ONE_USDC);
    let pool = test.read::<Pool>(&env.pool);
    // $10,000 of liquidity plus half of the $100 and $150 open fees.
    let backing = pool.liquidity + pool.insurance_fund;
    assert_eq!(backing, 10_125 * ONE_USDC);

    let index = funding_index_after_book_opens();
    let alice_funding = position_funding(SIDE_LONG, ALICE_SIZE, 0, index).unwrap();
    assert_eq!(alice_funding, -1_662_000, "the pool owes Alice $1.662");
    let alice_claim = (12_000 * ONE_USDC) as u128 + alice_funding.unsigned_abs();
    let haircut = backing as u128 * HAIRCUT_PRECISION as u128 / alice_claim;
    let alice_paid = (alice_claim * haircut / HAIRCUT_PRECISION as u128) as u64;
    assert!(alice_paid <= backing);
    assert_eq!(alice_paid, 10_124_999_990);

    let alice_fee = ALICE_SIZE / 1_000;
    close_position(test, &env).succeeds();
    expect(test).has_tokens(
        TRADER_COLLATERAL,
        ALICE_COLLATERAL - alice_fee + alice_paid - alice_fee,
    );
    // The payment emptied `liquidity` and took the rest from the insurance
    // fund, which then took half of Alice's close fee.
    let pool = test.read::<Pool>(&env.pool);
    assert_eq!(pool.cumulative_funding, index);
    assert_eq!(pool.liquidity, 0);
    assert_eq!(pool.insurance_fund, backing - alice_paid + alice_fee / 2);
    assert_vault_matches_ledger(test, &env);

    // Bob closes at the same price and pays his loss and funding in full.
    let bob_fee = BOB_SIZE / 1_000;
    let bob_loss = 18_000 * ONE_USDC;
    let bob_funding = position_funding(SIDE_SHORT, BOB_SIZE, 0, index).unwrap() as u64;
    assert_eq!(bob_funding, 2_493_000);
    close_position_for(test, &env, SECOND_TRADER, SECOND_TRADER_COLLATERAL).succeeds();
    expect(test).has_tokens(
        SECOND_TRADER_COLLATERAL,
        BOB_COLLATERAL - bob_fee - bob_loss - bob_funding - bob_fee,
    );
    let pool = test.read::<Pool>(&env.pool);
    assert_eq!(pool.liquidity, bob_loss + bob_funding);
    assert_eq!(pool.total_collateral, 0);
    assert_vault_matches_ledger(test, &env);
}

/// The same book against a pool that backs it: the haircut is one, and Alice
/// is paid her profit and the funding owed to her in full, out of
/// `liquidity`.
#[test]
fn winner_owed_funding_in_backed_pool_is_paid_in_full() {
    let test = &mut new_test();
    let env = open_book_owing_alice_funding(test, 100_000 * ONE_USDC);
    let index = funding_index_after_book_opens();
    let alice_funding_received = position_funding(SIDE_LONG, ALICE_SIZE, 0, index)
        .unwrap()
        .unsigned_abs() as u64;
    let alice_profit = 12_000 * ONE_USDC;

    let alice_fee = ALICE_SIZE / 1_000;
    close_position(test, &env).succeeds();
    expect(test).has_tokens(
        TRADER_COLLATERAL,
        ALICE_COLLATERAL - alice_fee + alice_profit + alice_funding_received - alice_fee,
    );
    assert_eq!(
        test.read::<Pool>(&env.pool).liquidity,
        100_000 * ONE_USDC - alice_profit - alice_funding_received
    );
    assert_vault_matches_ledger(test, &env);
}

/// A position that loses on price while owed funding nets the two before any
/// haircut. Here Alice's $10,000 long on $1,000 of net collateral loses $1,000
/// at $90 while owed $599.705 of funding from Eve's $1,000,000 short. Eve's
/// $100,000 profit stresses the $1,505 backing to h ~ 1.52%. Without netting,
/// Alice's funding would be haircut to ~$9.12 while her $1,000 loss settled in
/// full, failing close_position with POSITION_NOT_HEALTHY even though her
/// unhaircut equity ($599.705) is above maintenance ($500) so liquidate_position
/// rejects with POSITION_HEALTHY. Netting makes her a net payer of $400.295: she
/// closes for $589.705 and adds $400.295 to pool.liquidity.
#[test]
fn loser_owed_funding_in_stressed_pool_is_not_deadlocked() {
    let test = &mut new_test();
    let env = setup_with_funding(test, MAX_FUNDING_RATE_PER_SECOND);
    fund(test, PROVIDER, PROVIDER_COLLATERAL, 1_000 * ONE_USDC);
    add_liquidity(test, &env, 1_000 * ONE_USDC).succeeds();

    let eve_collateral = 200_000 * ONE_USDC;
    let eve_size = 1_000_000 * ONE_USDC;
    fund(
        test,
        SECOND_TRADER,
        SECOND_TRADER_COLLATERAL,
        eve_collateral,
    );
    open_position_for(
        test,
        &env,
        SECOND_TRADER,
        SECOND_TRADER_COLLATERAL,
        SIDE_SHORT,
        eve_collateral,
        eve_size,
    )
    .succeeds();

    let alice_collateral = 1_010 * ONE_USDC;
    let alice_size = 10_000 * ONE_USDC;
    fund(test, TRADER, TRADER_COLLATERAL, alice_collateral);
    open_position(test, &env, SIDE_LONG, alice_collateral, alice_size).succeeds();

    let elapsed: i64 = 216_500;
    let slot = elapsed as u64 * SLOTS_PER_SECOND;
    set_clock_at(test, slot, elapsed);
    set_feed_at_slot(test, dollars(90), slot, 0);

    let index = -(MAX_FUNDING_RATE_PER_SECOND as i128) * elapsed as i128;
    let alice_funding = position_funding(SIDE_LONG, alice_size, 0, index).unwrap();
    assert_eq!(alice_funding, -599_705_000);

    // Alice's unhaircut equity ($599.705) exceeds maintenance ($500), so she
    // cannot be liquidated.
    add_wallet(test, LIQUIDATOR);
    test.send(LiquidatePositionInstruction {
        liquidator: LIQUIDATOR,
        owner: TRADER,
        oracle_feed: FEED,
        collateral_mint: COLLATERAL_MINT,
        custody_vault: env.custody_vault,
        trader_collateral: TRADER_COLLATERAL,
        liquidator_collateral: LIQUIDATOR_COLLATERAL,
    })
    .fails(ProgramError::Custom(error::POSITION_HEALTHY));

    // Voluntary close must succeed: net loss is $400.295, close fee is $10,
    // so Alice receives $589.705 and pool.liquidity grows by $400.295.
    let alice_fee = alice_size / 1_000;
    let alice_net_loss: u64 = 1_000 * ONE_USDC - alice_funding.unsigned_abs() as u64;
    assert_eq!(alice_net_loss, 400_295_000);
    close_position(test, &env).succeeds();
    expect(test).has_tokens(
        TRADER_COLLATERAL,
        alice_collateral - alice_fee - alice_net_loss - alice_fee,
    );
    let pool = test.read::<Pool>(&env.pool);
    assert_eq!(pool.liquidity, 1_000 * ONE_USDC + alice_net_loss);
    assert_eq!(pool.insurance_fund, 510 * ONE_USDC);
    assert_vault_matches_ledger(test, &env);
}

/// The haircut counts the insurance fund as backing, so a profit larger than
/// `liquidity` but within `liquidity + insurance_fund` is paid in full: the
/// pool's liquidity first, the insurance fund for the rest.
#[test]
fn insurance_pays_profit_beyond_liquidity() {
    let test = &mut new_test();
    // A 5% open fee, half of which goes to the insurance fund.
    let env = setup_with(
        test,
        InitializePoolInstruction {
            open_fee_bps: 500,
            ..default_initialize_pool()
        },
    );
    fund(test, PROVIDER, PROVIDER_COLLATERAL, 1_700 * ONE_USDC);
    add_liquidity(test, &env, 1_700 * ONE_USDC).succeeds();

    // $500 open fee: $250 to the insurance fund, $1,100 of net collateral.
    let size = 10_000 * ONE_USDC;
    fund(test, TRADER, TRADER_COLLATERAL, 1_600 * ONE_USDC);
    open_position(test, &env, SIDE_LONG, 1_600 * ONE_USDC, size).succeeds();
    assert_eq!(test.read::<Pool>(&env.pool).insurance_fund, 250 * ONE_USDC);

    // At $118 the long is up $1,800: more than the $1,700 of liquidity, within
    // the $1,950 of liquidity plus insurance, so h = 1.
    pass_warmup(test);
    set_feed(test, dollars(118), 0);
    let profit = 1_800 * ONE_USDC;
    let close_fee = size / 1_000;
    close_position(test, &env).succeeds();
    expect(test).has_tokens(TRADER_COLLATERAL, 1_100 * ONE_USDC + profit - close_fee);

    let pool = test.read::<Pool>(&env.pool);
    assert_eq!(pool.liquidity, 0);
    // $100 of the profit came from the insurance fund, which then took half
    // of the $10 close fee.
    assert_eq!(pool.insurance_fund, 150 * ONE_USDC + close_fee / 2);
    assert_vault_matches_ledger(test, &env);
}

/// Shares are priced against assets-under-management, which counts a
/// trader's unrealized loss as the providers' gain, but that loss is still in
/// the trader's collateral. A withdrawal is capped at `liquidity`.
#[test]
fn remove_liquidity_capped_at_liquidity() {
    let test = &mut new_test();
    let env = setup(test);
    fund(test, PROVIDER, PROVIDER_COLLATERAL, 10_000 * ONE_USDC);
    add_liquidity(test, &env, 10_000 * ONE_USDC).succeeds();
    fund(test, TRADER, TRADER_COLLATERAL, 1_000 * ONE_USDC);
    open_position(test, &env, SIDE_LONG, 1_000 * ONE_USDC, 5_000 * ONE_USDC).succeeds();

    // At $80 the long is down $1,000, so assets-under-management is $11,000
    // against $10,000 of liquidity, and each share redeems 1.1 minor units
    // (the provider's shares plus the withheld minimum are 10,000 USDC of
    // shares). 9,090,909,092 shares would redeem 10,000,000,001, one minor
    // unit more than `liquidity`, and are refused.
    set_feed(test, dollars(80), 0);
    remove_liquidity(test, &env, 9_090_909_092)
        .fails(ProgramError::Custom(error::INSUFFICIENT_LIQUIDITY));

    // One share fewer redeems exactly the pool's liquidity.
    remove_liquidity(test, &env, 9_090_909_091).succeeds();
    expect(test).has_tokens(PROVIDER_COLLATERAL, 10_000 * ONE_USDC);
    assert_eq!(test.read::<Pool>(&env.pool).liquidity, 0);
    assert_vault_matches_ledger(test, &env);
}

/// `add_liquidity` values the pool rounding up. A $5,000 short entered at
/// $100 and marked at $99.99999999 is worth 4,999,999,999.5 minor units, so
/// traders are up half a minor unit. Rounded against the depositor that half
/// counts as nothing owed, assets-under-management stays at the pool's
/// 100,000 USDC of liquidity, and a 100,000 USDC deposit is minted exactly
/// 100,000 USDC of shares. Valuing the short at 4,999,999,999 would read the
/// pool one minor unit low and mint one share more.
#[test]
fn add_liquidity_values_the_pool_rounding_up() {
    let test = &mut new_test();
    let env = setup(test);
    fund(test, PROVIDER, PROVIDER_COLLATERAL, 200_000 * ONE_USDC);
    add_liquidity(test, &env, 100_000 * ONE_USDC).succeeds();
    fund(test, TRADER, TRADER_COLLATERAL, 1_000 * ONE_USDC);
    open_position(test, &env, SIDE_SHORT, 1_000 * ONE_USDC, 5_000 * ONE_USDC).succeeds();
    set_feed(test, dollars(100) - 1, 0);

    // The provider already holds the first deposit's 100,000 USDC of shares
    // less the withheld 1,000.
    add_liquidity(test, &env, 100_000 * ONE_USDC).succeeds();
    expect(test).has_tokens(PROVIDER_LP, 200_000 * ONE_USDC - 1_000);
    assert_eq!(test.read::<Pool>(&env.pool).liquidity, 200_000 * ONE_USDC);
    assert_vault_matches_ledger(test, &env);
}

/// `remove_liquidity` values the pool rounding down. A $5,000 long entered at
/// $100 and marked at $100.00000001 is worth 5,000,000,000.5 minor units, so
/// traders are up half a minor unit. Rounded against the withdrawing provider
/// that half counts as a whole unit owed, assets-under-management reads
/// 99,999,999,999, and the provider's 99,999,999,000 shares of 100,000,000,000
/// redeem 99,999,998,999.00000001, paid as 99,999,998,999. Valuing the long at
/// 5,000,000,000 would pay 99,999,999,000.
#[test]
fn remove_liquidity_values_the_pool_rounding_down() {
    let test = &mut new_test();
    let env = setup(test);
    fund(test, PROVIDER, PROVIDER_COLLATERAL, 100_000 * ONE_USDC);
    add_liquidity(test, &env, 100_000 * ONE_USDC).succeeds();
    fund(test, TRADER, TRADER_COLLATERAL, 1_000 * ONE_USDC);
    open_position(test, &env, SIDE_LONG, 1_000 * ONE_USDC, 5_000 * ONE_USDC).succeeds();
    set_feed(test, dollars(100) + 1, 0);

    let shares = test.tokens(PROVIDER_LP);
    assert_eq!(shares, 100_000 * ONE_USDC - 1_000);
    remove_liquidity(test, &env, shares).succeeds();
    expect(test).has_tokens(PROVIDER_COLLATERAL, 99_999_998_999);
    assert_eq!(test.read::<Pool>(&env.pool).liquidity, 1_001);
    assert_vault_matches_ledger(test, &env);
}

/// Open a $5,000 long with $1,000 of collateral against a $100,000 pool and
/// return the slot it opened in.
fn open_long_against_deep_pool(test: &mut Test, env: &Env) -> u64 {
    fund(test, PROVIDER, PROVIDER_COLLATERAL, 100_000 * ONE_USDC);
    add_liquidity(test, env, 100_000 * ONE_USDC).succeeds();
    fund(test, TRADER, TRADER_COLLATERAL, 1_000 * ONE_USDC);
    open_position(test, env, SIDE_LONG, 1_000 * ONE_USDC, 5_000 * ONE_USDC).succeeds();
    let position = test.read::<Position>(&position_address(&env.pool, &TRADER));
    position.entry_slot
}

/// One slot short of the warm-up, a profitable close is refused and the
/// position stays open.
#[test]
fn profit_blocked_before_maturation() {
    let test = &mut new_test();
    let env = setup(test);
    let entry_slot = open_long_against_deep_pool(test, &env);

    let (_, unix_timestamp) = clock(test);
    set_clock_at(test, entry_slot + PROFIT_WARMUP_SLOTS - 1, unix_timestamp);
    set_feed(test, dollars(110), 0);
    close_position(test, &env).fails(ProgramError::Custom(error::PROFIT_NOT_MATURED));
    assert_eq!(
        test.read::<Pool>(&env.pool).long_size,
        (5_000 * ONE_USDC) as u128
    );
    assert_eq!(test.tokens(TRADER_COLLATERAL), 0);
}

/// From exactly `entry_slot + profit_warmup_slots`, the profit is paid.
#[test]
fn profit_realized_after_maturation() {
    let test = &mut new_test();
    let env = setup(test);
    let entry_slot = open_long_against_deep_pool(test, &env);

    let (_, unix_timestamp) = clock(test);
    set_clock_at(test, entry_slot + PROFIT_WARMUP_SLOTS, unix_timestamp);
    set_feed(test, dollars(110), 0);
    let size = 5_000 * ONE_USDC;
    let fee = size / 1_000;
    close_position(test, &env).succeeds();
    expect(test).has_tokens(TRADER_COLLATERAL, 1_000 * ONE_USDC - fee + size / 10 - fee);
}

/// The warm-up holds back profit only: a losing position closes in the slot
/// it opened.
#[test]
fn loss_not_gated_by_maturation() {
    let test = &mut new_test();
    let env = setup(test);
    let entry_slot = open_long_against_deep_pool(test, &env);

    // Price falls 10% within the same slot: a $500 loss.
    set_feed(test, dollars(90), 0);
    assert_eq!(clock(test).0, entry_slot);
    let size = 5_000 * ONE_USDC;
    let fee = size / 1_000;
    let loss = size / 10;
    close_position(test, &env).succeeds();
    expect(test).has_tokens(TRADER_COLLATERAL, 1_000 * ONE_USDC - fee - loss - fee);
    assert_eq!(
        test.read::<Pool>(&env.pool).liquidity,
        100_000 * ONE_USDC + loss
    );
}

/// `insurance_fee_bps` of each open and close fee goes to the insurance fund,
/// rounded down, and the program keeps the rest, so no minor unit is lost.
#[test]
fn insurance_fund_funded_by_fees() {
    let test = &mut new_test();
    let env = setup_with(
        test,
        InitializePoolInstruction {
            insurance_fee_bps: 3_333,
            ..default_initialize_pool()
        },
    );
    fund(test, PROVIDER, PROVIDER_COLLATERAL, 100_000 * ONE_USDC);
    add_liquidity(test, &env, 100_000 * ONE_USDC).succeeds();

    // A size whose 0.1% fee is 1,234,567.89 minor units, rounded up to
    // 1,234,568: 3,333 basis points of that is 411,481.5, so the insurance
    // fund gets 411,481 (its cut rounds down) and the program the other 823,087.
    let size: u64 = 1_234_567_890;
    let fee = 1_234_568;
    let insurance_cut = 411_481;
    assert_eq!(size.div_ceil(1_000), fee);
    fund(test, TRADER, TRADER_COLLATERAL, 200 * ONE_USDC);
    open_position(test, &env, SIDE_LONG, 200 * ONE_USDC, size).succeeds();
    let pool = test.read::<Pool>(&env.pool);
    assert_eq!(pool.insurance_fund, insurance_cut);
    assert_eq!(pool.program_fees, fee - insurance_cut);

    // Closing at the open price charges the same fee again.
    close_position(test, &env).succeeds();
    let pool = test.read::<Pool>(&env.pool);
    assert_eq!(pool.insurance_fund, 2 * insurance_cut);
    assert_eq!(pool.program_fees, 2 * (fee - insurance_cut));
    assert_vault_matches_ledger(test, &env);
}

/// A $1,000 long with $110 of net collateral, liquidated after a 15% fall:
/// its $150 loss leaves equity at -$40.
fn open_long_and_gap_through_zero(test: &mut Test, env: &Env) {
    fund(test, PROVIDER, PROVIDER_COLLATERAL, 100_000 * ONE_USDC);
    add_liquidity(test, env, 100_000 * ONE_USDC).succeeds();
    fund(test, TRADER, TRADER_COLLATERAL, 160 * ONE_USDC);
    open_position(test, env, SIDE_LONG, 160 * ONE_USDC, 1_000 * ONE_USDC).succeeds();
    set_feed(test, dollars(85), 0);
}

/// A bankrupt position's deficit, its loss beyond its collateral, is paid by
/// the insurance fund when the fund holds enough.
#[test]
fn insurance_absorbs_bankruptcy_deficit() {
    let test = &mut new_test();
    // A 5% open fee, 90% of which goes to the insurance fund: $45 of the $50.
    let env = setup_with(
        test,
        InitializePoolInstruction {
            open_fee_bps: 500,
            insurance_fee_bps: 9_000,
            ..default_initialize_pool()
        },
    );
    open_long_and_gap_through_zero(test, &env);
    assert_eq!(test.read::<Pool>(&env.pool).insurance_fund, 45 * ONE_USDC);
    let liquidity_before = test.read::<Pool>(&env.pool).liquidity;

    liquidate(test, &env).succeeds();
    expect(test).has_tokens(LIQUIDATOR_COLLATERAL, 0);

    // The fund pays the $40 deficit, so the providers keep the $110 of
    // collateral and are credited the full $150 loss.
    let pool = test.read::<Pool>(&env.pool);
    assert_eq!(pool.insurance_fund, 5 * ONE_USDC);
    assert_eq!(pool.liquidity, liquidity_before + 150 * ONE_USDC);
    assert_vault_matches_ledger(test, &env);
}

/// A position already below zero equity can still be liquidated by anyone.
/// Its equity cannot pay the liquidation fee, so the fee is forgiven and the
/// liquidator receives nothing. The insurance fund pays as much of the deficit
/// as it holds, and the liquidity providers bear only the rest.
#[test]
fn liquidation_of_bankrupt_position_charges_insurance_before_liquidity() {
    let test = &mut new_test();
    // A 5% open fee, half of which goes to the insurance fund: $25 of the $50.
    let env = setup_with(
        test,
        InitializePoolInstruction {
            open_fee_bps: 500,
            ..default_initialize_pool()
        },
    );
    open_long_and_gap_through_zero(test, &env);
    assert_eq!(test.read::<Pool>(&env.pool).insurance_fund, 25 * ONE_USDC);
    let liquidity_before = test.read::<Pool>(&env.pool).liquidity;

    let position = position_address(&env.pool, &TRADER);
    liquidate(test, &env).succeeds();
    expect(test)
        .is_closed(position)
        .has_tokens(LIQUIDATOR_COLLATERAL, 0)
        .has_tokens(TRADER_COLLATERAL, 0);

    // The $40 deficit: $25 from the insurance fund, $15 borne by the
    // providers, who keep the $110 of collateral plus the fund's $25.
    let pool = test.read::<Pool>(&env.pool);
    assert_eq!(pool.insurance_fund, 0);
    assert_eq!(pool.liquidity, liquidity_before + 135 * ONE_USDC);
    assert_eq!(pool.long_size, 0);
    assert_eq!(pool.total_collateral, 0);
    assert_vault_matches_ledger(test, &env);
}

/// Every fee rounds up, and so does the maintenance requirement, so none is
/// a minor unit short in the trader's favour. A position one minor unit over
/// $5,000 pays $5.000001 to open and the same to close: 0.1% of it is
/// 5,000,000.001 minor units, rounded up to 5,000,001. The insurance fund's
/// half of a fee rounds down, and the program takes the odd unit. The same
/// position is liquidatable at an equity of 250,000,001 minor units, the
/// maintenance requirement 250,000,000.05 rounded up, where a requirement
/// rounded down would have left it one minor unit too healthy, and the
/// liquidation fee is 50,000,001. The liquidation also charges the 5,000,001
/// close fee.
#[test]
fn fees_and_maintenance_requirement_round_up() {
    let test = &mut new_test();
    let env = setup(test);
    fund(test, PROVIDER, PROVIDER_COLLATERAL, 100_000 * ONE_USDC);
    add_liquidity(test, &env, 100_000 * ONE_USDC).succeeds();
    let collateral = 1_000 * ONE_USDC;
    let size = 5_000 * ONE_USDC + 1;
    let fee = 5_000_001;
    fund(test, TRADER, TRADER_COLLATERAL, 2 * collateral);

    open_position(test, &env, SIDE_LONG, collateral, size).succeeds();
    let pool = test.read::<Pool>(&env.pool);
    assert_eq!(pool.insurance_fund, 2_500_000);
    assert_eq!(pool.program_fees, 2_500_001);
    assert_eq!(pool.total_collateral, collateral - fee);
    let position = test.read::<Position>(&position_address(&env.pool, &TRADER));
    assert_eq!(position.collateral, collateral - fee);

    // Closing at the entry price settles no profit or loss, so the payout is
    // the net collateral less the close fee.
    close_position(test, &env).succeeds();
    expect(test).has_tokens(TRADER_COLLATERAL, 2 * collateral - fee - fee);
    let pool = test.read::<Pool>(&env.pool);
    assert_eq!(pool.insurance_fund, 2 * 2_500_000);
    assert_eq!(pool.program_fees, 2 * 2_500_001);

    // The same position again, taken to an equity of exactly the rounded-up
    // maintenance requirement: $85.10000005 loses it 744,999,997.65 minor
    // units, a loss of 744,999,998 once floored against the trader.
    open_position(test, &env, SIDE_LONG, collateral, size).succeeds();
    set_feed(test, 8_510_000_005, 0);
    liquidate(test, &env).succeeds();
    expect(test)
        .has_tokens(LIQUIDATOR_COLLATERAL, 50_000_001)
        // The trader is refunded the equity less the close fee and the
        // liquidation fee.
        .has_tokens(
            TRADER_COLLATERAL,
            collateral - fee - fee + (250_000_001 - fee - 50_000_001),
        );
    assert_vault_matches_ledger(test, &env);
}

/// `basis_points_of` rounds up, so an amount that is not an exact multiple
/// rounds to the next minor unit and the smallest non-zero amount pays a whole
/// unit; an exact multiple is unchanged. `basis_points_of_rounded_down`
/// splits a fee the pool already holds, so it rounds the other way.
#[test]
fn basis_points_of_rounds_up_and_the_insurance_split_rounds_down() {
    assert_eq!(basis_points_of(5_000 * ONE_USDC, 10).unwrap(), 5 * ONE_USDC);
    assert_eq!(
        basis_points_of(5_000 * ONE_USDC + 1, 10).unwrap(),
        5_000_001
    );
    assert_eq!(basis_points_of(1, 10).unwrap(), 1);
    assert_eq!(basis_points_of(0, 10).unwrap(), 0);
    // Widened to `u128`, so the largest amount does not overflow.
    assert_eq!(basis_points_of(u64::MAX, 10_000).unwrap(), u64::MAX);
    assert_eq!(
        basis_points_of_rounded_down(5_000_001, 5_000).unwrap(),
        2_500_000
    );
    assert_eq!(basis_points_of_rounded_down(1, 5_000).unwrap(), 0);
}

/// `position_pnl` floors toward negative infinity rather than truncating
/// toward zero. A position of 1,000 minor units entered at 3 and marked at 2
/// has lost 333.33 minor units: truncation would book a loss of 333, floor
/// books 334, so the fraction goes to the pool. A profit of 333.33 still
/// books 333, the same as truncation, and a short is floored the same way.
#[test]
fn position_pnl_rounds_against_the_trader() {
    assert_eq!(position_pnl(SIDE_LONG, 1_000, 3, 2).unwrap(), -334);
    assert_eq!(position_pnl(SIDE_LONG, 1_000, 3, 4).unwrap(), 333);
    assert_eq!(position_pnl(SIDE_SHORT, 1_000, 3, 4).unwrap(), -334);
    assert_eq!(position_pnl(SIDE_SHORT, 1_000, 3, 2).unwrap(), 333);
    // A whole number of minor units is unchanged.
    assert_eq!(position_pnl(SIDE_LONG, 1_000, 4, 2).unwrap(), -500);
}

/// `position_funding` rounds up, toward positive infinity, so a fraction of a
/// minor unit goes to the pool. A funding index that moves 1,500,000 (in
/// `FUNDING_PRECISION` units of 10^9) on a position of 1,000 minor units is
/// 1.5 minor units. A trader who pays is charged 2, where truncation would
/// charge 1; a trader who is paid receives 1, the same as truncation. A short
/// is rounded the same way as a long.
#[test]
fn position_funding_rounds_against_the_trader() {
    // The index rises: longs pay, shorts are paid.
    assert_eq!(position_funding(SIDE_LONG, 1_000, 0, 1_500_000).unwrap(), 2);
    assert_eq!(
        position_funding(SIDE_SHORT, 1_000, 0, 1_500_000).unwrap(),
        -1
    );
    // The index falls: shorts pay, longs are paid.
    assert_eq!(
        position_funding(SIDE_SHORT, 1_000, 0, -1_500_000).unwrap(),
        2
    );
    assert_eq!(
        position_funding(SIDE_LONG, 1_000, 0, -1_500_000).unwrap(),
        -1
    );
    // A whole number of minor units is unchanged.
    assert_eq!(position_funding(SIDE_LONG, 1_000, 0, 2_000_000).unwrap(), 2);
    assert_eq!(
        position_funding(SIDE_SHORT, 1_000, 0, 2_000_000).unwrap(),
        -2
    );
}

#[test]
fn initialize_pool_rejects_insurance_fee_at_or_above_full_fee() {
    let test = &mut new_test();
    add_pool_prerequisites(test);
    test.send(InitializePoolInstruction {
        insurance_fee_bps: 10_000,
        ..default_initialize_pool()
    })
    .fails(ProgramError::Custom(error::INVALID_PARAMETER));
    test.send(InitializePoolInstruction {
        insurance_fee_bps: 9_999,
        ..default_initialize_pool()
    })
    .succeeds();
}

#[test]
fn initialize_pool_rejects_close_fee_at_or_above_maintenance_margin() {
    let test = &mut new_test();
    // A pool whose close fee reached the maintenance margin could strand a
    // position that is too healthy to liquidate but too poor to pay the fee to
    // close, so initialize_pool refuses the configuration.
    add_pool_prerequisites(test);
    init_pool(test, 500, 600).fails(ProgramError::Custom(error::INVALID_PARAMETER));
    init_pool(test, 500, 500).fails(ProgramError::Custom(error::INVALID_PARAMETER));
    // One basis point below the maintenance margin is accepted.
    init_pool(test, 500, 499).succeeds();
}

#[test]
fn initialize_pool_records_the_margins_band_and_average() {
    let test = &mut new_test();
    let env = setup(test);
    let pool = test.read::<Pool>(&env.pool);
    assert_eq!(pool.initial_margin_bps, 1_000);
    assert_eq!(pool.max_price_deviation_bps, 2_000);
    // The average starts at the oracle price the pool was created against.
    assert_eq!(pool.average_price, dollars(100) as u64);
}

#[test]
fn initialize_pool_rejects_initial_margin_at_or_below_maintenance() {
    let test = &mut new_test();
    // An initial margin at or below the 5% maintenance margin would let a
    // position open already liquidatable.
    add_pool_prerequisites(test);
    for initial_margin_bps in [500, 350] {
        test.send(InitializePoolInstruction {
            initial_margin_bps,
            ..default_initialize_pool()
        })
        .fails(ProgramError::Custom(
            error::INITIAL_MARGIN_NOT_ABOVE_MAINTENANCE,
        ));
    }
    // Above 100% of notional is refused too.
    test.send(InitializePoolInstruction {
        initial_margin_bps: 10_001,
        ..default_initialize_pool()
    })
    .fails(ProgramError::Custom(error::INVALID_PARAMETER));
    // One basis point above the maintenance margin is accepted.
    test.send(InitializePoolInstruction {
        initial_margin_bps: 501,
        ..default_initialize_pool()
    })
    .succeeds();
}

#[test]
fn initialize_pool_rejects_price_deviation_outside_range() {
    let test = &mut new_test();
    add_pool_prerequisites(test);
    for max_price_deviation_bps in [0, 10_000] {
        test.send(InitializePoolInstruction {
            max_price_deviation_bps,
            ..default_initialize_pool()
        })
        .fails(ProgramError::Custom(error::INVALID_PRICE_DEVIATION));
    }
    test.send(InitializePoolInstruction {
        max_price_deviation_bps: 9_999,
        ..default_initialize_pool()
    })
    .succeeds();
}

/// A single oracle print far from the pool's average cannot be traded at: the
/// open is refused before the price is folded into the average.
#[test]
fn open_rejected_when_oracle_jumps_outside_band() {
    let test = &mut new_test();
    let env = setup(test);
    fund(test, PROVIDER, PROVIDER_COLLATERAL, 100_000 * ONE_USDC);
    add_liquidity(test, &env, 100_000 * ONE_USDC).succeeds();
    fund(test, TRADER, TRADER_COLLATERAL, 1_000 * ONE_USDC);
    let size = 5_000 * ONE_USDC;

    // The band is 20% around the $100 average: $125 and $79 are outside it.
    for outside_price in [dollars(125), dollars(79)] {
        set_feed(test, outside_price, 0);
        open_position(test, &env, SIDE_LONG, 1_000 * ONE_USDC, size)
            .fails(ProgramError::Custom(error::PRICE_OUTSIDE_BAND));
        // The refused open folded nothing into the average.
        assert_eq!(pool_state(test, &env).0, dollars(100) as u64);
    }

    // $118 is inside the band, and opens at that price.
    set_feed(test, dollars(118), 0);
    open_position(test, &env, SIDE_LONG, 1_000 * ONE_USDC, size).succeeds();
    let position = test.read::<Position>(&position_address(&env.pool, &TRADER));
    assert_eq!(position.entry_price, dollars(118) as u64);
}

#[test]
fn close_rejected_when_oracle_jumps_outside_band() {
    let test = &mut new_test();
    let env = setup(test);
    fund(test, PROVIDER, PROVIDER_COLLATERAL, 100_000 * ONE_USDC);
    add_liquidity(test, &env, 100_000 * ONE_USDC).succeeds();
    let collateral = 1_000 * ONE_USDC;
    let size = 5_000 * ONE_USDC;
    fund(test, TRADER, TRADER_COLLATERAL, collateral);
    open_position(test, &env, SIDE_LONG, collateral, size).succeeds();

    // A jump to $125 would pay the long $1,250, but $125 is 25% from the
    // $100 average, outside the 20% band.
    set_feed(test, dollars(125), 0);
    close_position(test, &env).fails(ProgramError::Custom(error::PRICE_OUTSIDE_BAND));

    // At $115, inside the band and after the warm-up, the close goes through
    // and pays the 15% gain.
    pass_warmup(test);
    set_feed(test, dollars(115), 0);
    let fee = size / 1_000;
    let profit = size * 15 / 100;
    close_position(test, &env).succeeds();
    expect(test).has_tokens(TRADER_COLLATERAL, collateral - fee + profit - fee);
}

/// Liquidation has no band check: a genuine crash is when positions go
/// underwater, so the pool has to be able to liquidate through one.
#[test]
fn liquidation_runs_outside_band() {
    let test = &mut new_test();
    let env = setup(test);
    fund(test, PROVIDER, PROVIDER_COLLATERAL, 100_000 * ONE_USDC);
    add_liquidity(test, &env, 100_000 * ONE_USDC).succeeds();
    fund(test, TRADER, TRADER_COLLATERAL, 1_100 * ONE_USDC);
    open_position(test, &env, SIDE_LONG, 1_100 * ONE_USDC, 10_000 * ONE_USDC).succeeds();

    // $75 is 25% below the $100 average, so the owner cannot close there.
    set_feed(test, dollars(75), 0);
    close_position(test, &env).fails(ProgramError::Custom(error::PRICE_OUTSIDE_BAND));

    add_wallet(test, LIQUIDATOR);
    let position = position_address(&env.pool, &TRADER);
    test.send(LiquidatePositionInstruction {
        liquidator: LIQUIDATOR,
        owner: TRADER,
        oracle_feed: FEED,
        collateral_mint: COLLATERAL_MINT,
        custody_vault: env.custody_vault,
        trader_collateral: TRADER_COLLATERAL,
        liquidator_collateral: LIQUIDATOR_COLLATERAL,
    })
    .succeeds();
    expect(test).is_closed(position);
    assert_eq!(test.read::<Pool>(&env.pool).long_size, 0);
}

#[test]
fn liquidity_changes_rejected_when_oracle_jumps_outside_band() {
    let test = &mut new_test();
    let env = setup(test);
    fund(test, PROVIDER, PROVIDER_COLLATERAL, 15_000 * ONE_USDC);
    add_liquidity(test, &env, 10_000 * ONE_USDC).succeeds();
    let shares = test.tokens(PROVIDER_LP);

    // $76 is 24% below the $100 average.
    set_feed(test, dollars(76), 0);
    add_liquidity(test, &env, 5_000 * ONE_USDC)
        .fails(ProgramError::Custom(error::PRICE_OUTSIDE_BAND));
    remove_liquidity(test, &env, shares).fails(ProgramError::Custom(error::PRICE_OUTSIDE_BAND));
}

/// After a genuine move outside the band, anyone can walk the average toward
/// the new price with `update_price_average`, and trading resumes once the
/// price is back inside the band.
#[test]
fn price_average_catches_up_after_genuine_move() {
    let test = &mut new_test();
    let env = setup(test);
    fund(test, PROVIDER, PROVIDER_COLLATERAL, 100_000 * ONE_USDC);
    add_liquidity(test, &env, 100_000 * ONE_USDC).succeeds();
    let collateral = 1_000 * ONE_USDC;
    let size = 5_000 * ONE_USDC;
    fund(test, TRADER, TRADER_COLLATERAL, collateral);

    // NVDAx reprices from $100 to $130, 30% away from the average.
    let new_price = dollars(130);
    set_feed(test, new_price, 0);
    open_position(test, &env, SIDE_LONG, collateral, size)
        .fails(ProgramError::Custom(error::PRICE_OUTSIDE_BAND));

    // Every two minutes the keeper calls `update_price_average`. Each call
    // credits the two minutes since the previous read to the price that read
    // saw, a fifth of the window. The first call credits $100, the price
    // before the move, and records $130; each later call moves the average a
    // fifth of the remaining gap to $130: $100, then $106, then $110.80. $130
    // is within 20% of any average from $108.34 up, so the third update
    // reopens trading.
    let mut updates = 0;
    loop {
        update_average_after(test, &env, 120, new_price).succeeds();
        updates += 1;
        let opened = open_position(test, &env, SIDE_LONG, collateral, size);
        if opened.is_ok() {
            break;
        }
        opened.fails(ProgramError::Custom(error::PRICE_OUTSIDE_BAND));
        assert!(updates < 10, "the average never caught up");
    }
    assert_eq!(updates, 3);
    let (average_price, last_oracle_price, _) = pool_state(test, &env);
    assert_eq!(average_price, 11_080_000_000);
    assert_eq!(last_oracle_price, new_price as u64);
}

#[test]
fn single_update_moves_average_by_elapsed_fraction() {
    let test = &mut new_test();
    let env = setup(test);
    let (_, _, created_at) = pool_state(test, &env);

    // The first update after the oracle moves to $115 credits the four
    // minutes since creation to $100, the price seen at creation, so the
    // average stays at $100 and $115 is recorded for the next read.
    update_average_after(test, &env, 240, dollars(115)).succeeds();
    assert_eq!(
        pool_state(test, &env),
        (dollars(100) as u64, dollars(115) as u64, created_at + 240)
    );

    // Four more minutes at $115 are 240 of the 600-second window, so the next
    // update moves the average 240/600 of the way from $100 to $115: to $106.
    update_average_after(test, &env, 240, dollars(115)).succeeds();
    assert_eq!(
        pool_state(test, &env),
        (dollars(106) as u64, dollars(115) as u64, created_at + 480)
    );

    // Fifteen minutes is more than a full window, so the next update replaces
    // the average with $115, the price at the previous read, and records the
    // fall to $97. One more update credits $97 for a full window.
    update_average_after(test, &env, 900, dollars(97)).succeeds();
    assert_eq!(
        pool_state(test, &env),
        (dollars(115) as u64, dollars(97) as u64, created_at + 1_380)
    );
    update_average_after(test, &env, 900, dollars(97)).succeeds();
    assert_eq!(pool_state(test, &env).0, dollars(97) as u64);
}

/// A pool left idle for more than a window cannot have its average set by one
/// read of a manipulated price. The read only records the price; the interval
/// before it is credited to the price seen at the read before. Once a read of
/// the real price replaces it, the manipulated price has moved the average
/// only by the seconds between the two reads.
#[test]
fn one_manipulated_read_after_idle_does_not_move_average() {
    let test = &mut new_test();
    let env = setup(test);
    fund(test, PROVIDER, PROVIDER_COLLATERAL, 100_000 * ONE_USDC);
    add_liquidity(test, &env, 100_000 * ONE_USDC).succeeds();
    let collateral = 1_000 * ONE_USDC;
    fund(test, TRADER, TRADER_COLLATERAL, collateral);

    // Fifteen idle minutes, then the oracle is pushed to $160 and
    // `update_price_average` is called. The average stays at $100.
    update_average_after(test, &env, 900, dollars(160)).succeeds();
    let (average_price, last_oracle_price, _) = pool_state(test, &env);
    assert_eq!(average_price, dollars(100) as u64);
    assert_eq!(last_oracle_price, dollars(160) as u64);

    // Six seconds later the oracle is back at $100 and is read again. The six
    // seconds are credited to $160: the average moves 6/600 of the $60 gap,
    // to $100.60, and $100 replaces $160 as the latest observation.
    update_average_after(test, &env, 6, dollars(100)).succeeds();
    let (average_price, last_oracle_price, last_fold) = pool_state(test, &env);
    assert_eq!(average_price, 10_060_000_000);
    assert_eq!(last_oracle_price, dollars(100) as u64);

    // An open at $160 is still refused.
    set_feed_at_slot(test, dollars(160), last_fold as u64 * SLOTS_PER_SECOND, 0);
    open_position(test, &env, SIDE_LONG, collateral, 5_000 * ONE_USDC)
        .fails(ProgramError::Custom(error::PRICE_OUTSIDE_BAND));
}

/// The trader's own liquidity-provider share account, for the funding round
/// trip.
const TRADER_LP: Address = Address::new_from_array([23; 32]);
/// A week, in seconds.
const WEEK: i64 = 604_800;

/// A $10,000 long with $5,000 of collateral, open for a week at the maximum
/// funding rate against 100,000 USDC of liquidity, with the price back at
/// $100. It owes 1,675.296 USDC of funding, which reaches `liquidity` only
/// when it closes.
fn long_owing_a_week_of_funding(test: &mut Test, trader_extra: u64) -> Env {
    let env = setup_with_funding(test, MAX_FUNDING_RATE_PER_SECOND);
    fund(test, PROVIDER, PROVIDER_COLLATERAL, 100_000 * ONE_USDC);
    add_liquidity(test, &env, 100_000 * ONE_USDC).succeeds();
    fund(
        test,
        TRADER,
        TRADER_COLLATERAL,
        5_000 * ONE_USDC + trader_extra,
    );
    open_position(test, &env, SIDE_LONG, 5_000 * ONE_USDC, 10_000 * ONE_USDC).succeeds();
    let week_slots = WEEK as u64 * SLOTS_PER_SECOND;
    set_clock_at(test, week_slots, WEEK);
    set_feed_at_slot(test, dollars(100), week_slots, 0);
    env
}

/// Accrued funding is part of the liquidity providers' value. A lone long owes
/// a week of funding, which reaches `liquidity` only when the position closes.
/// The trader adds 900,000 USDC of liquidity just before closing and removes
/// it just after. Priced without the accrued funding, that deposit bought in
/// below value and took back about 90% of the trader's own funding payment;
/// priced with it, the trader's liquidity comes back with no gain and the
/// honest provider earns the funding.
#[test]
fn liquidity_round_trip_around_a_close_does_not_recapture_funding() {
    let test = &mut new_test();
    let round_trip = 900_000 * ONE_USDC;
    let env = long_owing_a_week_of_funding(test, round_trip);
    let honest_shares = test.tokens(PROVIDER_LP);
    let funding = 10_000 * ONE_USDC * MAX_FUNDING_RATE_PER_SECOND * WEEK as u64 / FUNDING_PRECISION;
    assert_eq!(funding, 1_675_296_000);

    test.send(AddLiquidityInstruction {
        provider: TRADER,
        oracle_feed: FEED,
        collateral_mint: COLLATERAL_MINT,
        custody_vault: env.custody_vault,
        provider_collateral: TRADER_COLLATERAL,
        provider_lp: TRADER_LP,
        amount: round_trip,
        minimum_shares_out: 0,
    })
    .succeeds();
    // Priced with the accrued funding, the deposit buys fewer shares than its
    // USDC minor units.
    let trader_shares = test.tokens(TRADER_LP);
    assert_eq!(trader_shares, 885_170_769_505);
    let before_close = test.tokens(TRADER_COLLATERAL);
    close_position(test, &env).succeeds();
    let close_payout = test.tokens(TRADER_COLLATERAL) - before_close;
    test.send(RemoveLiquidityInstruction {
        provider: TRADER,
        oracle_feed: FEED,
        collateral_mint: COLLATERAL_MINT,
        custody_vault: env.custody_vault,
        provider_collateral: TRADER_COLLATERAL,
        provider_lp: TRADER_LP,
        shares: trader_shares,
        minimum_amount_out: 0,
    })
    .succeeds();
    let withdrawn = test.tokens(TRADER_COLLATERAL) - before_close - close_payout;

    let honest_before = test.tokens(PROVIDER_COLLATERAL);
    remove_liquidity(test, &env, honest_shares).succeeds();
    let honest_gain =
        (test.tokens(PROVIDER_COLLATERAL) - honest_before) as i128 - honest_shares as i128;
    // The round trip returns its deposit less a minor unit of rounding, and
    // the honest provider earns the funding less 16 minor units: the withheld
    // minimum's slice, and rounding.
    assert_eq!(withdrawn, round_trip - 1);
    assert_eq!(honest_gain, 1_675_295_984);
    assert_vault_matches_ledger(test, &env);
}

/// Accrued funding counts toward the providers' value, but like traders'
/// unrealized losses it is not in `liquidity` until the position settles, so a
/// withdrawal is still capped at `liquidity` (`remove_liquidity_capped_at_liquidity`).
/// A sole provider cannot take out its whole value while a long owes a week of
/// funding; once the long closes and pays it, it can.
#[test]
fn withdrawal_capped_at_liquidity_while_funding_is_owed() {
    let test = &mut new_test();
    let env = long_owing_a_week_of_funding(test, 0);
    let shares = test.tokens(PROVIDER_LP);
    // The provider's shares are worth the 100,000 USDC of liquidity plus most
    // of the 1,675.296 USDC of funding owed, more than `liquidity` holds.
    assert_eq!(test.read::<Pool>(&env.pool).liquidity, 100_000 * ONE_USDC);
    remove_liquidity(test, &env, shares).fails(ProgramError::Custom(error::INSUFFICIENT_LIQUIDITY));

    close_position(test, &env).succeeds();
    let before = test.tokens(PROVIDER_COLLATERAL);
    remove_liquidity(test, &env, shares).succeeds();
    // The close paid the funding into `liquidity`, so the same withdrawal now
    // pays out, leaving only the withheld minimum's slice.
    assert_eq!(test.tokens(PROVIDER_COLLATERAL) - before, 101_675_294_983);
    assert_eq!(test.read::<Pool>(&env.pool).liquidity, 1_017);
    assert_vault_matches_ledger(test, &env);
}

#[test]
fn net_entry_funding_reverses_on_close_and_liquidation() {
    let test = &mut new_test();
    let env = setup_with_funding(test, MAX_FUNDING_RATE_PER_SECOND);
    let collateral = 1_100 * ONE_USDC;
    let size = 10_000 * ONE_USDC;
    let liquidity = 100_000 * ONE_USDC;
    fund(
        test,
        PROVIDER,
        PROVIDER_COLLATERAL,
        liquidity + collateral + liquidity + 83_100,
    );
    add_liquidity(test, &env, liquidity).succeeds();
    open_position_for(
        test,
        &env,
        PROVIDER,
        PROVIDER_COLLATERAL,
        SIDE_SHORT,
        collateral,
        size / 2,
    )
    .succeeds();

    // The first short drives the index below zero. Both later entries use it.
    update_average_after(test, &env, 60, dollars(100)).succeeds();
    fund(test, TRADER, TRADER_COLLATERAL, collateral);
    open_position(test, &env, SIDE_LONG, collateral, size).succeeds();
    let index = test.read::<Pool>(&env.pool).cumulative_funding;
    assert!(index < 0);
    let weight = i128::from(size) * index;
    let total = |test: &Test| test.read::<Pool>(&env.pool).net_entry_funding;
    assert_eq!(total(test), weight);
    fund(test, SECOND_TRADER, SECOND_TRADER_COLLATERAL, collateral);
    open_position_for(
        test,
        &env,
        SECOND_TRADER,
        SECOND_TRADER_COLLATERAL,
        SIDE_SHORT,
        collateral,
        size / 2,
    )
    .succeeds();
    assert_eq!(total(test), weight / 2);

    // Equal open sizes cancel at the current index, but the first short
    // already owes 5,000 USDC × 277 × 60 / 1e9 = 83,100 minor units.
    // A deposit equal to the marked value must double the effective supply.
    let shares = test.tokens(PROVIDER_LP);
    add_liquidity(test, &env, liquidity + 83_100).succeeds();
    assert_eq!(test.tokens(PROVIDER_LP) - shares, liquidity);

    close_position_for(test, &env, SECOND_TRADER, SECOND_TRADER_COLLATERAL).succeeds();
    assert_eq!(total(test), weight);
    // Liquidation must remove the original weight even after the index moves.
    update_average_after(test, &env, 10, dollars(91)).succeeds();
    liquidate(test, &env).succeeds();
    assert_ne!(test.read::<Pool>(&env.pool).cumulative_funding, index);
    assert_eq!(total(test), 0);
    assert_vault_matches_ledger(test, &env);
}
