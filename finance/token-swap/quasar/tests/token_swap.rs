//! quasar-test integration tests for the constant-product AMM: config and
//! pool creation (which takes the creator's first deposit), deposits
//! (including the ratio-clamp regression tests and the front-run that the
//! first deposit closes), withdrawals, swaps, admin-fee claims, and every
//! slippage guard rail.

use {
    quasar_lang::{
        Address,
        client::Instruction,
        error::Error,
        sysvar::{Rent, SysvarData},
        wrapper::ProgramId,
    },
    quasar_spl::token::Token,
    quasar_test::{Outcome, Test},
    quasar_token_swap::{
        DepositLiquidityArgs, ID, InitializeConfigArgs, InitializePoolArgs, SwapTokensArgs,
        WithdrawLiquidityArgs,
        error::AmmError,
        state::{Config, PoolConfig},
    },
    solana_program_option::COption,
    solana_program_pack::Pack,
    spl_token_interface::state::{Account as SplTokenAccount, AccountState, Mint as SplMint},
};

const SYSTEM: Address = Address::new_from_array([0; 32]);

// A wallet's starting balance, 10 SOL.
const WALLET_LAMPORTS: u64 = 10_000_000_000;

/// The program and classic SPL Token. The System Program and the Clock and
/// Rent sysvars are always there.
fn new_test() -> Test {
    let mut test = Test::new(ID, "quasar_token_swap");
    test.add_elf(Token::ID, Test::spl_token_elf());
    test
}

/// An account as the harness holds it.
struct Snapshot {
    owner: Address,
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
            .map(|(_, owner, _, data)| Snapshot { owner, data })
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

    fn has_supply(&self, key: Address, expected: u64) -> &Self {
        let supply = SplMint::unpack(self.0.data(&key)).expect("a mint").supply;
        assert_eq!(supply, expected, "unexpected mint supply for {key}");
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

fn config_address() -> Address {
    Address::find_program_address(&[b"config"], &ID).0
}

fn pool_address(config: &Address, mint_a: &Address, mint_b: &Address) -> Address {
    Address::find_program_address(&[config.as_ref(), mint_a.as_ref(), mint_b.as_ref()], &ID).0
}

fn lp_mint_address(config: &Address, mint_a: &Address, mint_b: &Address) -> Address {
    Address::find_program_address(
        &[
            b"liquidity",
            config.as_ref(),
            mint_a.as_ref(),
            mint_b.as_ref(),
        ],
        &ID,
    )
    .0
}

fn reserve_address(prefix: &[u8], pool_config: &Address) -> Address {
    Address::find_program_address(&[prefix, pool_config.as_ref()], &ID).0
}

/// An instruction the tests send, named and laid out as the 0.1.0 client's
/// builders were: the pool's PDAs and the programs are derived, not passed.
trait Ix {
    fn build(self, test: &mut Test) -> Instruction;
}

struct InitializeConfigInstruction {
    admin: Address,
    payer: Address,
    program_data: Address,
    fee: u16,
    admin_share_bps: u16,
}

impl Ix for InitializeConfigInstruction {
    fn build(self, test: &mut Test) -> Instruction {
        let config = config_address();
        add_empty(test, config);
        add_empty(test, self.admin);
        quasar_token_swap::initialize_config::instruction(
            (config, self.admin, self.payer, self.program_data, SYSTEM),
            InitializeConfigArgs {
                fee: self.fee,
                admin_share_bps: self.admin_share_bps,
            },
        )
    }
}

struct InitializePoolInstruction {
    mint_a: Address,
    mint_b: Address,
    creator: Address,
    creator_token_a: Address,
    creator_token_b: Address,
    liquidity_provider_token: Address,
    payer: Address,
    amount_a: u64,
    amount_b: u64,
}

impl Ix for InitializePoolInstruction {
    fn build(self, test: &mut Test) -> Instruction {
        let config = config_address();
        let pool_config = pool_address(&config, &self.mint_a, &self.mint_b);
        let lp_mint = lp_mint_address(&config, &self.mint_a, &self.mint_b);
        let pool_a = reserve_address(b"pool_a", &pool_config);
        let pool_b = reserve_address(b"pool_b", &pool_config);
        for key in [
            pool_config,
            lp_mint,
            pool_a,
            pool_b,
            self.liquidity_provider_token,
        ] {
            add_empty(test, key);
        }
        quasar_token_swap::initialize_pool::instruction(
            (
                config,
                pool_config,
                lp_mint,
                self.mint_a,
                self.mint_b,
                pool_a,
                pool_b,
                self.creator,
                self.creator_token_a,
                self.creator_token_b,
                self.liquidity_provider_token,
                self.payer,
                Token::ID,
                SYSTEM,
                Rent::ID,
            ),
            InitializePoolArgs {
                amount_a: self.amount_a,
                amount_b: self.amount_b,
            },
        )
    }
}

struct DepositLiquidityInstruction {
    depositor: Address,
    mint_a: Address,
    mint_b: Address,
    pool_a: Address,
    pool_b: Address,
    liquidity_provider_token: Address,
    token_a: Address,
    token_b: Address,
    payer: Address,
    amount_a: u64,
    amount_b: u64,
    minimum_lp_tokens_out: u64,
}

impl Ix for DepositLiquidityInstruction {
    fn build(self, test: &mut Test) -> Instruction {
        let config = config_address();
        let pool_config = pool_address(&config, &self.mint_a, &self.mint_b);
        let lp_mint = lp_mint_address(&config, &self.mint_a, &self.mint_b);
        add_empty(test, self.liquidity_provider_token);
        quasar_token_swap::deposit_liquidity::instruction(
            (
                config,
                pool_config,
                self.depositor,
                lp_mint,
                self.mint_a,
                self.mint_b,
                self.pool_a,
                self.pool_b,
                self.liquidity_provider_token,
                self.token_a,
                self.token_b,
                self.payer,
                Token::ID,
                SYSTEM,
            ),
            DepositLiquidityArgs {
                amount_a: self.amount_a,
                amount_b: self.amount_b,
                minimum_lp_tokens_out: self.minimum_lp_tokens_out,
            },
        )
    }
}

struct WithdrawLiquidityInstruction {
    depositor: Address,
    mint_a: Address,
    mint_b: Address,
    pool_a: Address,
    pool_b: Address,
    liquidity_provider_token: Address,
    token_a: Address,
    token_b: Address,
    payer: Address,
    amount: u64,
    minimum_token_a_out: u64,
    minimum_token_b_out: u64,
}

impl Ix for WithdrawLiquidityInstruction {
    fn build(self, test: &mut Test) -> Instruction {
        let config = config_address();
        let pool_config = pool_address(&config, &self.mint_a, &self.mint_b);
        let lp_mint = lp_mint_address(&config, &self.mint_a, &self.mint_b);
        add_empty(test, self.token_a);
        add_empty(test, self.token_b);
        quasar_token_swap::withdraw_liquidity::instruction(
            (
                config,
                pool_config,
                self.depositor,
                lp_mint,
                self.mint_a,
                self.mint_b,
                self.pool_a,
                self.pool_b,
                self.liquidity_provider_token,
                self.token_a,
                self.token_b,
                self.payer,
                Token::ID,
                SYSTEM,
            ),
            WithdrawLiquidityArgs {
                amount: self.amount,
                minimum_token_a_out: self.minimum_token_a_out,
                minimum_token_b_out: self.minimum_token_b_out,
            },
        )
    }
}

struct SwapTokensInstruction {
    trader: Address,
    mint_a: Address,
    mint_b: Address,
    pool_a: Address,
    pool_b: Address,
    token_a: Address,
    token_b: Address,
    payer: Address,
    input_is_token_a: bool,
    input_amount: u64,
    min_output_amount: u64,
}

impl Ix for SwapTokensInstruction {
    fn build(self, test: &mut Test) -> Instruction {
        let config = config_address();
        let pool_config = pool_address(&config, &self.mint_a, &self.mint_b);
        add_empty(test, self.token_a);
        add_empty(test, self.token_b);
        quasar_token_swap::swap_tokens::instruction(
            (
                config,
                pool_config,
                self.trader,
                self.mint_a,
                self.mint_b,
                self.pool_a,
                self.pool_b,
                self.token_a,
                self.token_b,
                self.payer,
                Token::ID,
                SYSTEM,
            ),
            SwapTokensArgs {
                input_is_token_a: self.input_is_token_a,
                input_amount: self.input_amount,
                min_output_amount: self.min_output_amount,
            },
        )
    }
}

struct ClaimAdminFeesInstruction {
    mint_a: Address,
    mint_b: Address,
    pool_a: Address,
    pool_b: Address,
    admin: Address,
    admin_token_a: Address,
    admin_token_b: Address,
}

impl Ix for ClaimAdminFeesInstruction {
    fn build(self, _test: &mut Test) -> Instruction {
        let config = config_address();
        let pool_config = pool_address(&config, &self.mint_a, &self.mint_b);
        quasar_token_swap::claim_admin_fees::instruction(
            (
                config,
                pool_config,
                self.mint_a,
                self.mint_b,
                self.pool_a,
                self.pool_b,
                self.admin,
                self.admin_token_a,
                self.admin_token_b,
                Token::ID,
            ),
            (),
        )
    }
}

/// `amount * numerator / denominator` in u128 with checked ops, narrowed back
/// to u64. Mirrors the program's ratio math for computing expected values.
fn mul_div(amount: u64, numerator: u64, denominator: u64) -> u64 {
    u64::try_from(
        (amount as u128)
            .checked_mul(numerator as u128)
            .expect("mul_div: product overflow")
            .checked_div(denominator as u128)
            .expect("mul_div: divide by zero"),
    )
    .expect("mul_div: result exceeds u64")
}

/// `amount * numerator / denominator` rounded up, in u128 with checked ops.
/// Mirrors the program's fee math: the swap fee and the admin's slice of it
/// both round against the trader and the LPs.
fn mul_div_ceil(amount: u64, numerator: u64, denominator: u64) -> u64 {
    u64::try_from(
        (amount as u128)
            .checked_mul(numerator as u128)
            .expect("mul_div_ceil: product overflow")
            .div_ceil(denominator as u128),
    )
    .expect("mul_div_ceil: result exceeds u64")
}

/// Constant-product quote mirroring the program's swap math, on effective
/// reserves: output = taxed_input * pool_out / (pool_in + taxed_input), where
/// taxed_input = input - ceil(input * fee_bps / 10_000). All products in u128.
fn expected_swap_output(input: u64, fee_bps: u64, pool_in: u64, pool_out: u64) -> u64 {
    let fee_amount = mul_div_ceil(input, fee_bps, quasar_token_swap::BASIS_POINTS_DIVISOR);
    let taxed_input = input.checked_sub(fee_amount).expect("fee exceeds input");
    let divisor = pool_in.checked_add(taxed_input).expect("reserve overflow");
    mul_div(taxed_input, pool_out, divisor)
}

/// Trading fee passed to `initialize_config`, in basis points.
const POOL_FEE_BPS: u64 = 30;
/// Admin's share of the trading fee, in basis points.
const ADMIN_SHARE_BPS: u16 = 1_667;

// Deterministic addresses.
const ADMIN: Address = Address::new_from_array([1; 32]);
const PAYER: Address = Address::new_from_array([2; 32]);
const MINT_A: Address = Address::new_from_array([3; 32]);
const MINT_B: Address = Address::new_from_array([4; 32]);
// The pool's creator, whose first deposit opens it in `initialize_pool`.
const CREATOR: Address = Address::new_from_array([7; 32]);
const CREATOR_TOKEN_A: Address = Address::new_from_array([8; 32]);
const CREATOR_TOKEN_B: Address = Address::new_from_array([9; 32]);
const CREATOR_LP: Address = Address::new_from_array([10; 32]);
// A second, independent depositor.
const DEPOSITOR: Address = Address::new_from_array([11; 32]);
const DEPOSITOR_TOKEN_A: Address = Address::new_from_array([12; 32]);
const DEPOSITOR_TOKEN_B: Address = Address::new_from_array([13; 32]);
const DEPOSITOR_LP: Address = Address::new_from_array([14; 32]);
// A trader and the withdraw/claim destinations.
const TRADER: Address = Address::new_from_array([15; 32]);
const TRADER_TOKEN_A: Address = Address::new_from_array([16; 32]);
const TRADER_TOKEN_B: Address = Address::new_from_array([17; 32]);
const RECV_A: Address = Address::new_from_array([18; 32]);
const RECV_B: Address = Address::new_from_array([19; 32]);
const ADMIN_TOKEN_A: Address = Address::new_from_array([20; 32]);
const ADMIN_TOKEN_B: Address = Address::new_from_array([21; 32]);
const BAD_ACTOR: Address = Address::new_from_array([22; 32]);
const BAD_TOKEN_A: Address = Address::new_from_array([23; 32]);
const BAD_TOKEN_B: Address = Address::new_from_array([24; 32]);

/// The pool's address, derived as the program derives it.
fn pool_config_address() -> Address {
    let config = config_address();
    pool_address(&config, &MINT_A, &MINT_B)
}

/// The pool's token A reserve, a PDA of the pool.
fn pool_a() -> Address {
    reserve_address(b"pool_a", &pool_config_address())
}

/// The pool's token B reserve, a PDA of the pool.
fn pool_b() -> Address {
    reserve_address(b"pool_b", &pool_config_address())
}

struct PoolEnv {
    pool_config: Address,
    lp_mint: Address,
}

/// The loader that owns every upgradeable program and its `ProgramData`
/// account.
const UPGRADEABLE_LOADER_ID: Address =
    Address::from_str_const("BPFLoaderUpgradeab1e11111111111111111111111");

/// The `ProgramData` account the loader keeps for this program.
fn program_data_address() -> Address {
    Address::find_program_address(&[quasar_token_swap::ID.as_ref()], &UPGRADEABLE_LOADER_ID).0
}

/// Install this program's `ProgramData` account naming `upgrade_authority`,
/// as a real deploy by that wallet would. The layout is a 4-byte tag, an
/// 8-byte slot, a 1-byte "has authority" flag, then the authority's address.
fn add_program_data(test: &mut Test, upgrade_authority: Address) {
    let mut data = vec![3, 0, 0, 0];
    data.extend_from_slice(&0u64.to_le_bytes());
    data.push(1);
    data.extend_from_slice(upgrade_authority.as_ref());
    test.set(
        program_data_address(),
        UPGRADEABLE_LOADER_ID,
        1_000_000_000,
        data,
    );
}

/// `PAYER` deployed the program, so it is the upgrade authority and the only
/// wallet that can create the config.
fn initialize_config(test: &mut Test, fee: u16, admin_share_bps: u16) -> Outcome {
    add_wallet(test, PAYER);
    add_program_data(test, PAYER);
    test.send(InitializeConfigInstruction {
        admin: ADMIN,
        payer: PAYER,
        program_data: program_data_address(),
        fee,
        admin_share_bps,
    })
}

/// Creates the config and the two mints: everything a pool needs except
/// itself, so a test can build an `initialize_pool` the pool refuses.
fn setup_config_and_mints(test: &mut Test) {
    initialize_config(test, POOL_FEE_BPS as u16, ADMIN_SHARE_BPS).succeeds();

    // Pre-populate mint accounts (no onchain minting needed for tests).
    add_mint(test, MINT_A, PAYER, 6);
    add_mint(test, MINT_B, PAYER, 6);
}

/// `initialize_pool` with the creator's first deposit of `amount_a` /
/// `amount_b`, taken from `CREATOR_TOKEN_A` / `CREATOR_TOKEN_B`, which must
/// already hold them. The pool_config, LP-mint and reserve PDAs are all
/// derived by the builder; the reserves are owned by pool_config.
fn send_initialize_pool(test: &mut Test, amount_a: u64, amount_b: u64) -> Outcome {
    test.send(InitializePoolInstruction {
        mint_a: MINT_A,
        mint_b: MINT_B,
        creator: CREATOR,
        creator_token_a: CREATOR_TOKEN_A,
        creator_token_b: CREATOR_TOKEN_B,
        liquidity_provider_token: CREATOR_LP,
        payer: PAYER,
        amount_a,
        amount_b,
    })
}

/// Creates config + two mints + a pool opened with the creator's deposit of
/// exactly `amount_a` / `amount_b`. The creator's LP tokens are at
/// `CREATOR_LP`.
fn setup_pool(test: &mut Test, amount_a: u64, amount_b: u64) -> PoolEnv {
    setup_config_and_mints(test);
    fund(
        test,
        CREATOR,
        CREATOR_TOKEN_A,
        CREATOR_TOKEN_B,
        amount_a,
        amount_b,
    );
    send_initialize_pool(test, amount_a, amount_b).succeeds();

    let config = config_address();
    PoolEnv {
        pool_config: pool_address(&config, &MINT_A, &MINT_B),
        lp_mint: lp_mint_address(&config, &MINT_A, &MINT_B),
    }
}

/// Overwrites an SPL token account's balance in place (the `amount` is the
/// u64 at bytes 64..72), for states no instruction can produce.
fn set_token_balance(test: &mut Test, address: Address, amount: u64) {
    let mut data = test.data(&address).to_vec();
    data[64..72].copy_from_slice(&amount.to_le_bytes());
    let (owner, lamports) = (test.owner(&address), test.lamports(&address));
    test.set(address, owner, lamports, data);
}

/// Fund a depositor wallet with token A/B accounts holding the given amounts.
fn fund(
    test: &mut Test,
    wallet: Address,
    token_a: Address,
    token_b: Address,
    amount_a: u64,
    amount_b: u64,
) {
    add_wallet(test, wallet);
    add_token_account(test, token_a, MINT_A, wallet, amount_a);
    add_token_account(test, token_b, MINT_B, wallet, amount_b);
}

#[allow(clippy::too_many_arguments)]
fn deposit(
    test: &mut Test,
    depositor: Address,
    token_a: Address,
    token_b: Address,
    lp_token: Address,
    amount_a: u64,
    amount_b: u64,
    minimum_lp_tokens_out: u64,
) -> Outcome {
    test.send(DepositLiquidityInstruction {
        depositor,
        mint_a: MINT_A,
        mint_b: MINT_B,
        pool_a: pool_a(),
        pool_b: pool_b(),
        liquidity_provider_token: lp_token,
        token_a,
        token_b,
        payer: PAYER,
        amount_a,
        amount_b,
        minimum_lp_tokens_out,
    })
}

fn swap(
    test: &mut Test,
    trader: Address,
    token_a: Address,
    token_b: Address,
    input_is_token_a: bool,
    input_amount: u64,
    min_output_amount: u64,
) -> Outcome {
    test.send(SwapTokensInstruction {
        trader,
        mint_a: MINT_A,
        mint_b: MINT_B,
        pool_a: pool_a(),
        pool_b: pool_b(),
        token_a,
        token_b,
        payer: PAYER,
        input_is_token_a,
        input_amount,
        min_output_amount,
    })
}

fn claim_fees(
    test: &mut Test,
    admin: Address,
    admin_token_a: Address,
    admin_token_b: Address,
) -> Outcome {
    test.send(ClaimAdminFeesInstruction {
        mint_a: MINT_A,
        mint_b: MINT_B,
        pool_a: pool_a(),
        pool_b: pool_b(),
        admin,
        admin_token_a,
        admin_token_b,
    })
}

// ─── initialize_config ───────────────────────────────────────────────────────────

/// Maria (`PAYER`) deployed the program, so she is its upgrade authority.
/// Before she has created the config, Mallory (`MALLORY`) calls
/// `initialize_config` naming a second wallet of hers as admin, with a 99.99%
/// fee and a 99.99% admin share. The config can only be created once and every pool uses it,
/// so if the first caller could create it Mallory would collect nearly all of
/// every swap for good. Only the upgrade authority may create it.
#[test]
fn initialize_config_refuses_a_caller_that_is_not_the_upgrade_authority() {
    let test = &mut new_test();
    const MALLORY: Address = Address::new_from_array([99; 32]);
    const MALLORY_ADMIN: Address = Address::new_from_array([98; 32]);
    add_wallet(test, PAYER);
    add_wallet(test, MALLORY);
    add_program_data(test, PAYER);
    let config = config_address();

    test.send(InitializeConfigInstruction {
        admin: MALLORY_ADMIN,
        payer: MALLORY,
        program_data: program_data_address(),
        fee: 9_999,
        admin_share_bps: 9_999,
    })
    .fails(AmmError::NotUpgradeAuthority);
    assert!(test.find(config).is_none(), "Mallory created the config");

    // Maria creates the config and the admin she names is recorded.
    test.send(InitializeConfigInstruction {
        admin: ADMIN,
        payer: PAYER,
        program_data: program_data_address(),
        fee: 30,
        admin_share_bps: 1_667,
    })
    .succeeds();
    assert_eq!(test.read::<Config>(&config).admin, ADMIN);
}

#[test]
fn initialize_config_records_admin_and_fees() {
    let test = &mut new_test();
    initialize_config(test, 30, 1_667).succeeds();

    let config = config_address();
    let state = test.read::<Config>(&config);
    assert_eq!(state.admin, ADMIN);
    assert_eq!(state.fee, 30);
    assert_eq!(state.admin_share_bps, 1_667);
}

#[test]
fn initialize_config_rejects_invalid_fee() {
    let test = &mut new_test();
    // fee >= 10_000 → invalid.
    initialize_config(test, 10_000, 1_667).fails(AmmError::InvalidFee);
}

#[test]
fn initialize_config_rejects_invalid_admin_share() {
    let test = &mut new_test();
    // admin_share_bps >= 10_000 → invalid.
    initialize_config(test, 30, 10_000).fails(AmmError::AdminShareTooHigh);
}

// ─── initialize_pool ─────────────────────────────────────────────────────────────

#[test]
fn initialize_pool_creates_pool_config_and_lp_mint() {
    let test = &mut new_test();
    let env = setup_pool(test, 4_000_000, 1_000_000);
    // The pool_config PDA must now exist and be owned by our program.
    let pc = test
        .find(env.pool_config)
        .expect("pool_config missing after initialize_pool");
    assert_eq!(pc.owner, ID);
    // LP mint PDA must be a valid SPL mint (82 bytes, owned by token program).
    let lp = test.find(env.lp_mint).expect("lp_mint missing");
    assert_eq!(lp.data.len(), 82, "LP mint should be 82 bytes");

    // pool_config is the authority for everything the pool holds: the LP
    // mint's mint authority (SPL mint layout: a 4-byte COption tag, 1 = Some,
    // then the 32-byte pubkey) and the owner of both reserves (SPL token
    // account layout: mint at 0..32, owner at 32..64).
    let expected: &[u8] = env.pool_config.as_ref();
    assert_eq!(
        &lp.data[0..4],
        &[1, 0, 0, 0],
        "LP mint must have an authority"
    );
    assert_eq!(
        &lp.data[4..36],
        expected,
        "LP mint authority must be pool_config"
    );
    for reserve in [pool_a(), pool_b()] {
        let account = test.find(reserve).expect("reserve missing");
        assert_eq!(
            &account.data[32..64],
            expected,
            "reserve owner must be pool_config"
        );
    }
}

/// The pool opens with the creator's deposit: both reserves hold it, the
/// creator's balances fell by it, the creator holds
/// `sqrt(a * b) - MINIMUM_LIQUIDITY` LP tokens, and that is the whole LP
/// supply, so the floor is minted to nobody.
#[test]
fn initialize_pool_takes_first_deposit() {
    let test = &mut new_test();
    setup_config_and_mints(test);
    fund(
        test,
        CREATOR,
        CREATOR_TOKEN_A,
        CREATOR_TOKEN_B,
        5_000_000,
        2_000_000,
    );
    let config = config_address();
    let lp_mint = lp_mint_address(&config, &MINT_A, &MINT_B);

    send_initialize_pool(test, 4_000_000, 1_000_000).succeeds();
    expect(test)
        .has_tokens(pool_a(), 4_000_000)
        .has_tokens(pool_b(), 1_000_000)
        .has_tokens(CREATOR_TOKEN_A, 5_000_000 - 4_000_000)
        .has_tokens(CREATOR_TOKEN_B, 2_000_000 - 1_000_000)
        // sqrt(4_000_000 * 1_000_000) = 2_000_000, minus the 100 floor.
        .has_tokens(CREATOR_LP, 2_000_000 - quasar_token_swap::MINIMUM_LIQUIDITY)
        .has_supply(lp_mint, 2_000_000 - quasar_token_swap::MINIMUM_LIQUIDITY);
}

/// A pool cannot open empty on either side: the first deposit sets the
/// price, and a zero reserve has none. Nothing is created when the
/// instruction fails.
#[test]
fn initialize_pool_rejects_zero_amount_a() {
    let test = &mut new_test();
    setup_config_and_mints(test);
    fund(
        test,
        CREATOR,
        CREATOR_TOKEN_A,
        CREATOR_TOKEN_B,
        4_000_000,
        1_000_000,
    );
    send_initialize_pool(test, 0, 1_000_000).fails(AmmError::EmptyInitialDeposit);
    assert!(
        test.find(pool_config_address()).is_none(),
        "no pool must exist after the refused initialize_pool"
    );
}

/// Pools are keyed by an ordered pair: creating the (B, A) pool beside the
/// (A, B) pool would split the pair's liquidity across two pools, so the
/// reversed order is refused. A pool of a mint against itself never reaches
/// the order check: the same address in the `mint_a` and `mint_b` slots is a
/// duplicate account, which Quasar's account parsing refuses with
/// `AccountBorrowFailed` before any handler code runs. The creator holds
/// enough of both tokens for the deposit, so the order check is what fails.
#[test]
fn initialize_pool_rejects_unordered_mints() {
    let test = &mut new_test();
    setup_pool(test, 4_000_000, 1_000_000);
    fund(
        test,
        CREATOR,
        CREATOR_TOKEN_A,
        CREATOR_TOKEN_B,
        4_000_000,
        1_000_000,
    );
    let reversed_lp = Address::new_from_array([28; 32]);

    test.send(InitializePoolInstruction {
        mint_a: MINT_B,
        mint_b: MINT_A,
        creator: CREATOR,
        creator_token_a: CREATOR_TOKEN_B,
        creator_token_b: CREATOR_TOKEN_A,
        liquidity_provider_token: reversed_lp,
        payer: PAYER,
        amount_a: 1_000_000,
        amount_b: 4_000_000,
    })
    .fails(AmmError::InvalidMintOrder);
    let config = config_address();
    assert!(
        test.find(pool_address(&config, &MINT_B, &MINT_A)).is_none(),
        "the reversed pool must not exist"
    );

    test.send(InitializePoolInstruction {
        mint_a: MINT_A,
        mint_b: MINT_A,
        creator: CREATOR,
        creator_token_a: CREATOR_TOKEN_A,
        creator_token_b: CREATOR_TOKEN_A,
        liquidity_provider_token: reversed_lp,
        payer: PAYER,
        amount_a: 1_000_000,
        amount_b: 1_000_000,
    })
    .fails(Error::DuplicateAccount);
}

#[test]
fn initialize_pool_rejects_zero_amount_b() {
    let test = &mut new_test();
    setup_config_and_mints(test);
    fund(
        test,
        CREATOR,
        CREATOR_TOKEN_A,
        CREATOR_TOKEN_B,
        4_000_000,
        1_000_000,
    );
    send_initialize_pool(test, 4_000_000, 0).fails(AmmError::EmptyInitialDeposit);
    assert!(
        test.find(pool_config_address()).is_none(),
        "no pool must exist after the refused initialize_pool"
    );
}

/// The floor boundary. A deposit whose square root is exactly
/// `MINIMUM_LIQUIDITY` would open a pool and mint its creator nothing, so it
/// is refused with `DepositTooSmall` and nothing is created; one unit above
/// it opens the pool and leaves the creator 1 LP token.
#[test]
fn initialize_pool_rejects_sqrt_equal_to_floor() {
    let test = &mut new_test();
    setup_config_and_mints(test);
    let one_above_floor = quasar_token_swap::MINIMUM_LIQUIDITY + 1;
    fund(
        test,
        CREATOR,
        CREATOR_TOKEN_A,
        CREATOR_TOKEN_B,
        one_above_floor,
        one_above_floor,
    );
    // sqrt(100 * 100) = 100 = MINIMUM_LIQUIDITY.
    send_initialize_pool(
        test,
        quasar_token_swap::MINIMUM_LIQUIDITY,
        quasar_token_swap::MINIMUM_LIQUIDITY,
    )
    .fails(AmmError::DepositTooSmall);
    assert!(
        test.find(pool_config_address()).is_none(),
        "no pool must exist after the refused initialize_pool"
    );

    // sqrt(101 * 101) = 101: the smallest pool that opens.
    send_initialize_pool(test, one_above_floor, one_above_floor).succeeds();
    expect(test).has_tokens(CREATOR_LP, 1);
}

// ─── deposit_liquidity ───────────────────────────────────────────────────────

/// The front-run. Maria (the creator) opens an ACME/USDC pool with 400 ACME
/// and 900 USDC, a price of 2.25 USDC per ACME, in one `initialize_pool`
/// call; the pool is created, funded and priced before anyone else can
/// touch it. Mallory then calls `deposit_liquidity` at once with a hostile
/// ratio, 400 ACME and 100 USDC (0.25 USDC per ACME). Her deposit is clamped
/// to Maria's ratio: her 100 USDC binds, only 44.444444 of her 400 ACME is
/// taken, and the pool still prices at 2.25 afterwards. The last part of the
/// test checks the refusal in code: a `deposit_liquidity` against a pool whose
/// effective reserves are zero fails with `EmptyPoolReserve`, so no
/// instruction lets a pool with no reserves take a depositor's ratio as its
/// price. (`initialize_pool` is the only instruction that creates a pool, and
/// `initialize_pool_rejects_zero_amount_a` / `_b` show it refuses a zero
/// side.)
#[test]
fn pool_creation_cannot_be_front_run() {
    let test = &mut new_test();
    let one: u64 = 10u64.pow(6); // both mints have 6 decimals
    setup_config_and_mints(test);
    // ACME is `MINT_A`, USDC is `MINT_B`.
    fund(
        test,
        CREATOR,
        CREATOR_TOKEN_A,
        CREATOR_TOKEN_B,
        400 * one,
        900 * one,
    );
    send_initialize_pool(test, 400 * one, 900 * one).succeeds();
    expect(test)
        .has_tokens(pool_a(), 400 * one)
        .has_tokens(pool_b(), 900 * one);

    // Mallory, with 400 ACME and 100 USDC, deposits all of both at once.
    fund(
        test,
        DEPOSITOR,
        DEPOSITOR_TOKEN_A,
        DEPOSITOR_TOKEN_B,
        400 * one,
        100 * one,
    );
    deposit(
        test,
        DEPOSITOR,
        DEPOSITOR_TOKEN_A,
        DEPOSITOR_TOKEN_B,
        DEPOSITOR_LP,
        400 * one,
        100 * one,
        0,
    )
    .succeeds();

    // 400 ACME would need 900 USDC at Maria's price, more than Mallory
    // offered, so her 100 USDC binds: 100 * 400 / 900 = 44.444444 ACME.
    let acme_taken = 400 * one - test.tokens(DEPOSITOR_TOKEN_A);
    let usdc_taken = 100 * one - test.tokens(DEPOSITOR_TOKEN_B);
    assert_eq!(acme_taken, 44_444_444);
    assert_eq!(usdc_taken, 100 * one);
    let pool_a_amount = test.tokens(pool_a());
    let pool_b_amount = test.tokens(pool_b());
    assert_eq!(pool_a_amount, 444_444_444);
    assert_eq!(pool_b_amount, 1_000 * one);
    // The price is still 2.25 USDC per ACME, to the cent.
    let price_in_cents = (pool_b_amount as u128) * 100 / (pool_a_amount as u128);
    assert_eq!(price_in_cents, 225);
    // Mallory is minted her share and nothing more: the LP supply is
    // sqrt(400 * 900) = 600 (floor included), and 100 USDC is a ninth of
    // the 900 in the pool, so min(44.444444 * 600 / 400, 100 * 600 / 900)
    // = 66.666666 LP tokens.
    assert_eq!(test.tokens(DEPOSITOR_LP), 66_666_666);

    // The pool can never be in this state through the program, so put it
    // there by hand: zero the token-A reserve's balance and show the handler
    // refuses to price a pool with an empty reserve. The balance check runs
    // first, so give Mallory the USDC she offers.
    set_token_balance(test, pool_a(), 0);
    set_token_balance(test, DEPOSITOR_TOKEN_B, 100 * one);
    deposit(
        test,
        DEPOSITOR,
        DEPOSITOR_TOKEN_A,
        DEPOSITOR_TOKEN_B,
        DEPOSITOR_LP,
        300 * one,
        100 * one,
        0,
    )
    .fails(AmmError::EmptyPoolReserve);
}

#[test]
fn deposit_liquidity_subsequent_proportional() {
    let test = &mut new_test();
    // The pool opens at a 1:4 ratio.
    setup_pool(test, 1_000_000, 4_000_000);
    let lp1_bal = test.tokens(CREATOR_LP);

    // Second depositor with the same 1:4 ratio gets proportional LP tokens.
    fund(
        test,
        DEPOSITOR,
        DEPOSITOR_TOKEN_A,
        DEPOSITOR_TOKEN_B,
        500_000,
        2_000_000,
    );
    deposit(
        test,
        DEPOSITOR,
        DEPOSITOR_TOKEN_A,
        DEPOSITOR_TOKEN_B,
        DEPOSITOR_LP,
        500_000,
        2_000_000,
        0,
    )
    .succeeds();
    let lp2_bal = test.tokens(DEPOSITOR_LP);

    // Half the creator's deposit mints half of that deposit's sqrt(a * b):
    // the LP it received plus the unminted floor, since deposits divide by
    // the same `supply + MINIMUM_LIQUIDITY` that withdrawals do.
    assert_eq!(lp1_bal, 2_000_000 - quasar_token_swap::MINIMUM_LIQUIDITY);
    assert_eq!(
        lp2_bal,
        (lp1_bal + quasar_token_swap::MINIMUM_LIQUIDITY) / 2
    );
}

/// Once every LP token is burned the floor's share of the reserves is still
/// in the pool, so the next deposit is clamped to the floor's ratio and mints
/// against the floor alone. Dividing by the bare supply of zero would mint
/// nothing and leave the pool unable to take deposits again.
#[test]
fn deposit_after_every_lp_token_is_burned() {
    let test = &mut new_test();
    setup_pool(test, 4_000_000, 4_000_000);
    let lp_balance = test.tokens(CREATOR_LP);

    // 3_999_900 * 4_000_000 / 4_000_000 of each side leaves; the floor's 100
    // of each side stays.
    withdraw(test, CREATOR, CREATOR_LP, RECV_A, RECV_B, lp_balance, 0, 0).succeeds();
    expect(test)
        .has_tokens(pool_a(), quasar_token_swap::MINIMUM_LIQUIDITY)
        .has_tokens(pool_b(), quasar_token_swap::MINIMUM_LIQUIDITY);

    // 1_000_000 * (0 + 100) / 100 = 1_000_000 LP tokens.
    fund(
        test,
        DEPOSITOR,
        DEPOSITOR_TOKEN_A,
        DEPOSITOR_TOKEN_B,
        1_000_000,
        1_000_000,
    );
    deposit(
        test,
        DEPOSITOR,
        DEPOSITOR_TOKEN_A,
        DEPOSITOR_TOKEN_B,
        DEPOSITOR_LP,
        1_000_000,
        1_000_000,
        0,
    )
    .succeeds();
    expect(test).has_tokens(DEPOSITOR_LP, 1_000_000);
}

#[test]
fn deposit_insufficient_funds_rejected() {
    let test = &mut new_test();
    setup_pool(test, 1_000_000, 1_000_000);

    // Fund with only 100 of each but request 1_000_000.
    fund(
        test,
        DEPOSITOR,
        DEPOSITOR_TOKEN_A,
        DEPOSITOR_TOKEN_B,
        100,
        100,
    );
    deposit(
        test,
        DEPOSITOR,
        DEPOSITOR_TOKEN_A,
        DEPOSITOR_TOKEN_B,
        DEPOSITOR_LP,
        1_000_000,
        1_000_000,
        0,
    )
    .fails(AmmError::InsufficientBalance);
}

/// Regression test for the ratio-clamp direction bug: with reserves at
/// pool_a > pool_b, logic that branches on RESERVE sizes (instead of which
/// USER amount is binding) scales `amount_a` UP to
/// `amount_b * pool_a / pool_b`, past both the user's stated amount and the
/// balance check. The correct try-A-then-B clamp scales token B DOWN instead.
#[test]
fn deposit_clamps_down_never_up() {
    let test = &mut new_test();
    // Open at a 4:1 ratio so pool_a > pool_b.
    let (pool_seed_a, pool_seed_b) = (4_000_000u64, 1_000_000u64);
    setup_pool(test, pool_seed_a, pool_seed_b);
    // Later deposits divide by the LP supply plus the unminted floor.
    let total_supply = test.tokens(CREATOR_LP) + quasar_token_swap::MINIMUM_LIQUIDITY;

    // Depositor offers 1_000_000 of each and holds exactly that much. The
    // old logic would try to pull 4_000_000 token A (scaling A UP); the
    // correct clamp uses all 1_000_000 A and scales B down to 250_000.
    let (stated_a, stated_b) = (1_000_000u64, 1_000_000u64);
    fund(
        test,
        DEPOSITOR,
        DEPOSITOR_TOKEN_A,
        DEPOSITOR_TOKEN_B,
        stated_a,
        stated_b,
    );

    let expected_b_pulled = mul_div(stated_a, pool_seed_b, pool_seed_a);
    let expected_lp = mul_div(stated_a, total_supply, pool_seed_a);

    deposit(
        test,
        DEPOSITOR,
        DEPOSITOR_TOKEN_A,
        DEPOSITOR_TOKEN_B,
        DEPOSITOR_LP,
        stated_a,
        stated_b,
        expected_lp,
    )
    .succeeds();
    expect(test)
        // Exact amounts pulled: all of A, ratio-clamped B, nothing more.
        .has_tokens(DEPOSITOR_TOKEN_A, 0)
        .has_tokens(DEPOSITOR_TOKEN_B, stated_b - expected_b_pulled)
        .has_tokens(pool_a(), pool_seed_a + stated_a)
        .has_tokens(pool_b(), pool_seed_b + expected_b_pulled)
        // LP mint must be proportional.
        .has_tokens(DEPOSITOR_LP, expected_lp);
}

/// Mirror of `deposit_clamps_down_never_up` with the reserves reversed
/// (pool_b > pool_a), so the binding side is token A's counterpart: the full
/// `amount_b` is used and `amount_a` is the side that covers the ratio.
#[test]
fn deposit_clamps_down_other_side() {
    let test = &mut new_test();
    // Open at a 1:4 ratio so pool_b > pool_a.
    let (pool_seed_a, pool_seed_b) = (1_000_000u64, 4_000_000u64);
    setup_pool(test, pool_seed_a, pool_seed_b);
    // Later deposits divide by the LP supply plus the unminted floor.
    let total_supply = test.tokens(CREATOR_LP) + quasar_token_swap::MINIMUM_LIQUIDITY;

    let (stated_a, stated_b) = (1_000_000u64, 1_000_000u64);
    fund(
        test,
        DEPOSITOR,
        DEPOSITOR_TOKEN_A,
        DEPOSITOR_TOKEN_B,
        stated_a,
        stated_b,
    );

    // amount_b_required for the full stated_a would be 4_000_000 > stated_b,
    // so amount_b binds: all of B is used and A is clamped down.
    let expected_a_pulled = mul_div(stated_b, pool_seed_a, pool_seed_b);
    let expected_lp = mul_div(stated_b, total_supply, pool_seed_b);

    deposit(
        test,
        DEPOSITOR,
        DEPOSITOR_TOKEN_A,
        DEPOSITOR_TOKEN_B,
        DEPOSITOR_LP,
        stated_a,
        stated_b,
        expected_lp,
    )
    .succeeds();
    expect(test)
        .has_tokens(DEPOSITOR_TOKEN_A, stated_a - expected_a_pulled)
        .has_tokens(DEPOSITOR_TOKEN_B, 0)
        .has_tokens(pool_a(), pool_seed_a + expected_a_pulled)
        .has_tokens(pool_b(), pool_seed_b + stated_b)
        // LP mint must be proportional.
        .has_tokens(DEPOSITOR_LP, expected_lp);
}

#[test]
fn deposit_slippage_rejected() {
    let test = &mut new_test();
    let (pool_seed_a, pool_seed_b) = (1_000_000u64, 1_000_000u64);
    setup_pool(test, pool_seed_a, pool_seed_b);
    // Later deposits divide by the LP supply plus the unminted floor.
    let total_supply = test.tokens(CREATOR_LP) + quasar_token_swap::MINIMUM_LIQUIDITY;

    let (stated_a, stated_b) = (500_000u64, 500_000u64);
    fund(
        test,
        DEPOSITOR,
        DEPOSITOR_TOKEN_A,
        DEPOSITOR_TOKEN_B,
        stated_a,
        stated_b,
    );

    // The pool will mint exactly this much; ask for one more.
    let exact_lp = mul_div(stated_a, total_supply, pool_seed_a);
    deposit(
        test,
        DEPOSITOR,
        DEPOSITOR_TOKEN_A,
        DEPOSITOR_TOKEN_B,
        DEPOSITOR_LP,
        stated_a,
        stated_b,
        exact_lp + 1,
    )
    .fails(AmmError::DepositBelowMinimum);

    // Nothing moved: depositor balances and pool reserves are unchanged.
    assert_eq!(
        test.tokens(DEPOSITOR_TOKEN_A),
        stated_a,
        "token A must be untouched after revert"
    );
    assert_eq!(
        test.tokens(DEPOSITOR_TOKEN_B),
        stated_b,
        "token B must be untouched after revert"
    );
    assert_eq!(
        test.tokens(pool_a()),
        pool_seed_a,
        "pool_a must be untouched after revert"
    );
    assert_eq!(
        test.tokens(pool_b()),
        pool_seed_b,
        "pool_b must be untouched after revert"
    );
}

// ─── withdraw_liquidity ──────────────────────────────────────────────────────

#[allow(clippy::too_many_arguments)]
fn withdraw(
    test: &mut Test,
    depositor: Address,
    lp_token: Address,
    recv_a: Address,
    recv_b: Address,
    amount: u64,
    minimum_token_a_out: u64,
    minimum_token_b_out: u64,
) -> Outcome {
    test.send(WithdrawLiquidityInstruction {
        depositor,
        mint_a: MINT_A,
        mint_b: MINT_B,
        pool_a: pool_a(),
        pool_b: pool_b(),
        liquidity_provider_token: lp_token,
        token_a: recv_a,
        token_b: recv_b,
        payer: PAYER,
        amount,
        minimum_token_a_out,
        minimum_token_b_out,
    })
}

#[test]
fn withdraw_liquidity_pays_the_proportional_share() {
    let test = &mut new_test();
    let amount_a = 2_000_000u64;
    let amount_b = 2_000_000u64;
    setup_pool(test, amount_a, amount_b);
    let lp_balance = test.tokens(CREATOR_LP);
    assert!(lp_balance > 0);

    // Withdraw half the LP tokens.
    let withdraw_amount = lp_balance / 2;

    // Expected proportional share, mirroring the program's formula:
    //   amount_out = lp_amount * reserve / (lp_supply + MINIMUM_LIQUIDITY)
    // The creator holds the entire LP supply, so supply == lp_balance.
    let divisor = lp_balance
        .checked_add(quasar_token_swap::MINIMUM_LIQUIDITY)
        .expect("divisor overflow");
    let expected_a = mul_div(withdraw_amount, amount_a, divisor);
    let expected_b = mul_div(withdraw_amount, amount_b, divisor);

    // Output token accounts are created by init(idempotent). Pass the exact
    // expected amounts as the slippage floors: the pool hasn't moved since
    // the quote, so the floors must be met.
    withdraw(
        test,
        CREATOR,
        CREATOR_LP,
        RECV_A,
        RECV_B,
        withdraw_amount,
        expected_a,
        expected_b,
    )
    .succeeds();
    expect(test)
        // The depositor received exactly the proportional share.
        .has_tokens(RECV_A, expected_a)
        .has_tokens(RECV_B, expected_b)
        // LP tokens were burned.
        .has_tokens(CREATOR_LP, lp_balance - withdraw_amount);
}

#[test]
fn withdraw_slippage_rejected() {
    let test = &mut new_test();
    setup_pool(test, 2_000_000, 2_000_000);
    let lp_balance = test.tokens(CREATOR_LP);

    let withdraw_amount = lp_balance / 2;
    let divisor = lp_balance
        .checked_add(quasar_token_swap::MINIMUM_LIQUIDITY)
        .expect("divisor overflow");
    let expected_a = mul_div(withdraw_amount, 2_000_000, divisor);

    // Floor on token A set just above what the pool will pay out.
    withdraw(
        test,
        CREATOR,
        CREATOR_LP,
        RECV_A,
        RECV_B,
        withdraw_amount,
        expected_a + 1,
        0,
    )
    .fails(AmmError::WithdrawalBelowMinimum);

    // Nothing moved: pool reserves and the LP balance are unchanged.
    assert_eq!(
        test.tokens(pool_a()),
        2_000_000,
        "pool_a must be untouched after revert"
    );
    assert_eq!(
        test.tokens(pool_b()),
        2_000_000,
        "pool_b must be untouched after revert"
    );
    assert_eq!(
        test.tokens(CREATOR_LP),
        lp_balance,
        "LP balance must be untouched after revert"
    );
}

// ─── swap_tokens ─────────────────────────────────────────────────────────────

#[test]
fn swap_a_to_b_conserves_balances() {
    let test = &mut new_test();
    let (pool_seed_a, pool_seed_b) = (10_000_000u64, 10_000_000u64);
    setup_pool(test, pool_seed_a, pool_seed_b);

    // Trader swaps 100_000 token A for token B (the output account is created
    // by init(idempotent)).
    let trader_funding = 1_000_000u64;
    add_wallet(test, TRADER);
    add_token_account(test, TRADER_TOKEN_A, MINT_A, TRADER, trader_funding);

    let input = 100_000u64;
    let expected_output = expected_swap_output(input, POOL_FEE_BPS, pool_seed_a, pool_seed_b);
    // floor = exact quote; the pool hasn't moved.
    swap(
        test,
        TRADER,
        TRADER_TOKEN_A,
        TRADER_TOKEN_B,
        true,
        input,
        expected_output,
    )
    .succeeds();
    expect(test)
        // Conservation: the trader pays exactly `input` and receives exactly
        // what the pool sent; nothing is minted or lost in transit.
        .has_tokens(TRADER_TOKEN_A, trader_funding - input)
        .has_tokens(TRADER_TOKEN_B, expected_output)
        .has_tokens(pool_a(), pool_seed_a + input)
        .has_tokens(pool_b(), pool_seed_b - expected_output);
}

#[test]
fn swap_b_to_a_conserves_balances() {
    let test = &mut new_test();
    let (pool_seed_a, pool_seed_b) = (10_000_000u64, 10_000_000u64);
    setup_pool(test, pool_seed_a, pool_seed_b);

    let trader_funding = 1_000_000u64;
    add_wallet(test, TRADER);
    add_token_account(test, TRADER_TOKEN_B, MINT_B, TRADER, trader_funding);

    let input = 100_000u64;
    let expected_output = expected_swap_output(input, POOL_FEE_BPS, pool_seed_b, pool_seed_a);
    // input_is_token_a = false.
    swap(
        test,
        TRADER,
        TRADER_TOKEN_A,
        TRADER_TOKEN_B,
        false,
        input,
        expected_output,
    )
    .succeeds();
    expect(test)
        .has_tokens(TRADER_TOKEN_B, trader_funding - input)
        .has_tokens(TRADER_TOKEN_A, expected_output)
        .has_tokens(pool_b(), pool_seed_b + input)
        .has_tokens(pool_a(), pool_seed_a - expected_output);
}

#[test]
fn swap_slippage_rejected() {
    let test = &mut new_test();
    setup_pool(test, 10_000_000, 10_000_000);

    add_wallet(test, TRADER);
    add_token_account(test, TRADER_TOKEN_A, MINT_A, TRADER, 1_000_000);

    // min_output set one above the exact quote, so the floor cannot be met.
    let input = 100_000u64;
    let quote = expected_swap_output(input, POOL_FEE_BPS, 10_000_000, 10_000_000);
    swap(
        test,
        TRADER,
        TRADER_TOKEN_A,
        TRADER_TOKEN_B,
        true,
        input,
        quote + 1,
    )
    .fails(AmmError::SlippageExceeded);

    // Nothing moved: the trader keeps their input and the pool is untouched.
    assert_eq!(
        test.tokens(TRADER_TOKEN_A),
        1_000_000,
        "trader balance must be untouched after revert"
    );
    assert_eq!(
        test.tokens(pool_a()),
        10_000_000,
        "pool_a must be untouched after revert"
    );
    assert_eq!(
        test.tokens(pool_b()),
        10_000_000,
        "pool_b must be untouched after revert"
    );
}

/// A swap that names a token account of its own as `pool_a` must be refused.
/// Without the `has_one(pool_a)` check the handler would price the trade from
/// that account's one-unit balance, send the trader's input into it (back to
/// the trader), and pay out nearly all of `pool_b` from the real reserve.
#[test]
fn swap_rejects_substituted_pool_vault() {
    let test = &mut new_test();
    setup_pool(test, 10_000_000, 10_000_000);

    add_wallet(test, BAD_ACTOR);
    add_token_account(test, BAD_TOKEN_A, MINT_A, BAD_ACTOR, 1_000_001);
    // A second mint-A account the attacker owns, holding one unit, passed as
    // the pool's token A reserve.
    let fake_pool_a = Address::new_from_array([25; 32]);
    add_token_account(test, fake_pool_a, MINT_A, BAD_ACTOR, 1);

    test.send(SwapTokensInstruction {
        trader: BAD_ACTOR,
        mint_a: MINT_A,
        mint_b: MINT_B,
        pool_a: fake_pool_a,
        pool_b: pool_b(),
        token_a: BAD_TOKEN_A,
        token_b: BAD_TOKEN_B,
        payer: PAYER,
        input_is_token_a: true,
        input_amount: 1_000_000,
        min_output_amount: 1,
    })
    .fails(AmmError::InvalidPoolVault);

    assert_eq!(
        test.tokens(pool_b()),
        10_000_000,
        "pool_b must be untouched after the refused swap"
    );
}

/// A pool with one funded reserve and one empty one cannot be reached through
/// the program (every pool opens with its creator's deposit of both tokens,
/// and no swap or withdrawal empties a side), so the test empties `pool_a` by
/// hand. Pricing a swap from that would pay the trader the whole of `pool_b`
/// for any input (`input * b / (0 + input) = b`), and the invariant check
/// would pass because the pre-trade product is zero, so the swap is refused.
#[test]
fn swap_rejects_empty_reserve() {
    let test = &mut new_test();
    setup_pool(test, 5_000_000, 5_000_000);
    let pool_b = pool_b();
    set_token_balance(test, pool_a(), 0);
    fund(test, TRADER, TRADER_TOKEN_A, TRADER_TOKEN_B, 1_000_000, 0);

    swap(
        test,
        TRADER,
        TRADER_TOKEN_A,
        TRADER_TOKEN_B,
        true,
        1_000_000,
        1,
    )
    .fails(AmmError::EmptyPoolReserve);

    assert_eq!(
        test.tokens(pool_b),
        5_000_000,
        "pool_b must be untouched after the refused swap"
    );
    assert_eq!(test.tokens(TRADER_TOKEN_B), 0);
}

/// A deposit that names the depositor's own token accounts as the reserves
/// must be refused. Without the `has_one` checks the LP tokens minted would be
/// priced from those accounts' balances, and the deposit would land in them.
#[test]
fn deposit_rejects_substituted_pool_vaults() {
    let test = &mut new_test();
    setup_pool(test, 10_000_000, 10_000_000);

    fund(
        test,
        BAD_ACTOR,
        BAD_TOKEN_A,
        BAD_TOKEN_B,
        1_000_000,
        1_000_000,
    );
    let fake_pool_a = Address::new_from_array([25; 32]);
    let fake_pool_b = Address::new_from_array([26; 32]);
    add_token_account(test, fake_pool_a, MINT_A, BAD_ACTOR, 1);
    add_token_account(test, fake_pool_b, MINT_B, BAD_ACTOR, 1);

    test.send(DepositLiquidityInstruction {
        depositor: BAD_ACTOR,
        mint_a: MINT_A,
        mint_b: MINT_B,
        pool_a: fake_pool_a,
        pool_b: fake_pool_b,
        liquidity_provider_token: Address::new_from_array([27; 32]),
        token_a: BAD_TOKEN_A,
        token_b: BAD_TOKEN_B,
        payer: PAYER,
        amount_a: 1_000_000,
        amount_b: 1_000_000,
        minimum_lp_tokens_out: 0,
    })
    .fails(AmmError::InvalidPoolVault);
}

// ─── claim_admin_fees ────────────────────────────────────────────────────────

#[test]
fn claim_admin_fees_pays_the_admin() {
    let test = &mut new_test();
    // Open the pool and do a swap so fees accumulate.
    setup_pool(test, 10_000_000, 10_000_000);
    add_wallet(test, TRADER);
    add_token_account(test, TRADER_TOKEN_A, MINT_A, TRADER, 1_000_000);
    swap(
        test,
        TRADER,
        TRADER_TOKEN_A,
        TRADER_TOKEN_B,
        true,
        500_000,
        1,
    )
    .succeeds();

    // Admin claims accumulated fees.
    add_wallet(test, ADMIN);
    add_token_account(test, ADMIN_TOKEN_A, MINT_A, ADMIN, 0);
    add_token_account(test, ADMIN_TOKEN_B, MINT_B, ADMIN, 0);

    // A was the input side: 500_000 at 30 bps is a 1_500 fee, of which
    // 1_500 * 1_667 / 10_000 = 250.05 is the admin's, owed as 251 because
    // the admin's slice rounds up against the LPs. The claim pays exactly
    // that and nothing on the B side.
    let expected_admin_a = mul_div_ceil(
        mul_div_ceil(
            500_000,
            POOL_FEE_BPS,
            quasar_token_swap::BASIS_POINTS_DIVISOR,
        ),
        ADMIN_SHARE_BPS as u64,
        quasar_token_swap::BASIS_POINTS_DIVISOR,
    );
    assert_eq!(expected_admin_a, 251);
    claim_fees(test, ADMIN, ADMIN_TOKEN_A, ADMIN_TOKEN_B).succeeds();
    expect(test)
        .has_tokens(ADMIN_TOKEN_A, expected_admin_a)
        .has_tokens(ADMIN_TOKEN_B, 0);
    let pool = test.read::<PoolConfig>(&pool_config_address());
    assert_eq!(pool.admin_fees_owed_a, 0);
}

/// The fee rounds against the trader. 100_001 of A at 30 bps is a fee of
/// 300.003, charged as 301; the admin's 1_667 bps of that is 50.18, owed as
/// 51. The curve prices the 99_700 that remain:
/// `99_700 * 10_000_000 / (10_000_000 + 99_700) = 98_715`.
#[test]
fn swap_fee_rounds_up() {
    let test = &mut new_test();
    setup_pool(test, 10_000_000, 10_000_000);
    add_wallet(test, TRADER);
    add_token_account(test, TRADER_TOKEN_A, MINT_A, TRADER, 1_000_000);

    let input = 100_001u64;
    assert_eq!(
        mul_div_ceil(input, POOL_FEE_BPS, quasar_token_swap::BASIS_POINTS_DIVISOR),
        301
    );
    assert_eq!(
        expected_swap_output(input, POOL_FEE_BPS, 10_000_000, 10_000_000),
        98_715
    );
    swap(
        test,
        TRADER,
        TRADER_TOKEN_A,
        TRADER_TOKEN_B,
        true,
        input,
        98_715,
    )
    .succeeds();
    expect(test)
        // The trader pays the whole input; the fee is taken from it.
        .has_tokens(pool_a(), 10_000_000 + input)
        .has_tokens(TRADER_TOKEN_B, 98_715);
    let pool = test.read::<PoolConfig>(&pool_config_address());
    assert_eq!(pool.admin_fees_owed_a, 51, "the admin's slice rounds up");
}

#[test]
fn claim_admin_fees_rejects_non_admin() {
    let test = &mut new_test();
    setup_pool(test, 10_000_000, 10_000_000);

    // Swap to accumulate some fees.
    add_wallet(test, TRADER);
    add_token_account(test, TRADER_TOKEN_A, MINT_A, TRADER, 1_000_000);
    swap(
        test,
        TRADER,
        TRADER_TOKEN_A,
        TRADER_TOKEN_B,
        true,
        100_000,
        1,
    )
    .succeeds();

    // Impersonator tries to claim with a wrong signer.
    add_wallet(test, BAD_ACTOR);
    add_token_account(test, BAD_TOKEN_A, MINT_A, BAD_ACTOR, 0);
    add_token_account(test, BAD_TOKEN_B, MINT_B, BAD_ACTOR, 0);

    claim_fees(test, BAD_ACTOR, BAD_TOKEN_A, BAD_TOKEN_B).fails(AmmError::Unauthorized);
}
