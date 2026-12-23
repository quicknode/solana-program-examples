//! quasar-test integration tests: open a venue, write a covered call and a
//! cash-secured put, buy them, exercise or let them expire, collect, and
//! prove every gate shuts (the expiry boundary from both sides, status
//! checks, and who may call what).

use {
    quasar_lang::{
        Address, ProgramError,
        client::Instruction,
        error::Error,
        pda,
        sysvar::{Rent, SysvarData},
        wrapper::ProgramId,
    },
    quasar_options::{
        BuyOptionArgs, ID, InitializeMarketArgs, WriteOptionArgs,
        constants::{KIND_CALL, KIND_PUT, STATUS_EXERCISED, STATUS_HELD, STATUS_LISTED},
        errors::OptionsError,
        instructions::shared::AssociatedTokenProgram,
        state::{Market, OptionContract},
    },
    quasar_spl::token::Token,
    quasar_test::{Outcome, Test},
    solana_program_option::COption,
    solana_program_pack::Pack,
    spl_token_interface::state::{Account as TokenAccount, AccountState, Mint},
};

const SYSTEM: Address = Address::new_from_array([0; 32]);
/// A wallet's starting balance, 10 SOL.
const WALLET_LAMPORTS: u64 = 10_000_000_000;

// The underlying is NVDAx (tokenized NVIDIA stock), which has 8 decimals,
// and the quote is USDC, which has 6: one NVDAx is 100_000_000 minor units
// and one USDC is 1_000_000.
const NVDAX_DECIMALS: u8 = 8;
const USDC_DECIMALS: u8 = 6;
const ONE_NVDAX: u64 = 100_000_000;
const ONE_USDC: u64 = 1_000_000;
// The venue charges 1% of every premium.
const FEE_BPS: u16 = 100;

// The System Program's `AccountAlreadyInUse` error, returned when an
// instruction tries to create an account that already exists.
const ACCOUNT_ALREADY_IN_USE: u32 = 0;

// The number Maria gives her market. With her address it is part of the
// market's address.
const MARKET_ID: u64 = 1;

// The walkthrough's call: 5 NVDAx at a 180 USDC strike per share, so the
// holder pays 5 x 180 = 900 USDC on exercise, asking 25 USDC for the option.
// And the put: 5 NVDAx at 150 USDC, so 750 USDC, asking 20 USDC.
const CALL_UNDERLYING: u64 = 5 * ONE_NVDAX;
const CALL_STRIKE_AMOUNT: u64 = 900 * ONE_USDC;
const CALL_PREMIUM: u64 = 25 * ONE_USDC;
const PUT_UNDERLYING: u64 = 5 * ONE_NVDAX;
const PUT_STRIKE_AMOUNT: u64 = 750 * ONE_USDC;
const PUT_PREMIUM: u64 = 20 * ONE_USDC;
const CALL_ID: u64 = 1;
const PUT_ID: u64 = 2;

// Every character starts with the standard wallet of 1,000 USDC; the story
// hands the writers 5 NVDAx.
const STANDARD_USDC: u64 = 1_000 * ONE_USDC;
const FIVE_NVDAX: u64 = 5 * ONE_NVDAX;

// A fixed unix timestamp the clock is warped to before anything is written,
// so the expiry a week later is deterministic.
const START_TIME: i64 = 1_750_000_000;
const SECONDS_PER_DAY: i64 = 24 * 60 * 60;
const EXPIRY: i64 = START_TIME + 7 * SECONDS_PER_DAY;

/// A wallet's NVDAx associated token account: the account the program's
/// writer handlers require and create.
const fn nvdax_account(wallet: Address) -> Address {
    pda::find(
        &[
            wallet.as_array(),
            Token::ID.as_array(),
            NVDAX_MINT.as_array(),
        ],
        &AssociatedTokenProgram::ID,
    )
    .0
}

// Deterministic addresses. Each NVDAx account is the wallet's associated
// token account.
const MARIA: Address = Address::new_from_array([1; 32]);
const NVDAX_MINT: Address = Address::new_from_array([2; 32]);
const USDC_MINT: Address = Address::new_from_array([3; 32]);
const MARIA_USDC: Address = Address::new_from_array([4; 32]);
const ALICE: Address = Address::new_from_array([5; 32]);
const ALICE_NVDAX: Address = nvdax_account(ALICE);
const ALICE_USDC: Address = Address::new_from_array([7; 32]);
const BOB: Address = Address::new_from_array([8; 32]);
const BOB_NVDAX: Address = nvdax_account(BOB);
const BOB_USDC: Address = Address::new_from_array([10; 32]);
const CAROL: Address = Address::new_from_array([11; 32]);
const CAROL_NVDAX: Address = nvdax_account(CAROL);
const CAROL_USDC: Address = Address::new_from_array([13; 32]);
const DAVE: Address = Address::new_from_array([14; 32]);
const DAVE_NVDAX: Address = nvdax_account(DAVE);
const DAVE_USDC: Address = Address::new_from_array([16; 32]);
const MALLORY: Address = Address::new_from_array([17; 32]);
const MALLORY_NVDAX: Address = nvdax_account(MALLORY);
const MALLORY_USDC: Address = Address::new_from_array([19; 32]);
// A second USDC account of Alice's, for the self-purchase test.
const ALICE_OTHER_USDC: Address = Address::new_from_array([20; 32]);

// ===========================================================================
// The harness: accounts, addresses, the clock, and the instructions
// ===========================================================================

/// The test harness with the program, classic SPL Token, and the Associated
/// Token Account program that the writer handlers call.
fn new_test() -> Test {
    let mut test = Test::new(ID, "quasar_options");
    test.add_elf(Token::ID, Test::spl_token_elf());
    test.add_elf(
        AssociatedTokenProgram::ID,
        mollusk_svm_programs_token::associated_token::ELF,
    );
    test
}

fn add_wallet(test: &mut Test, key: Address) {
    test.set(key, SYSTEM, WALLET_LAMPORTS, vec![]);
}

fn add_mint(test: &mut Test, key: Address, authority: Address, decimals: u8) {
    let mut data = vec![0; Mint::LEN];
    Mint {
        mint_authority: COption::Some(authority),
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

fn tokens(test: &Test, key: Address) -> u64 {
    TokenAccount::unpack(test.data(&key))
        .expect("a token account")
        .amount
}

/// Whether the test knows an account at `key`.
fn exists(test: &Test, key: Address) -> bool {
    test.state().iter().any(|(known, ..)| *known == key)
}

/// Set the clock to `unix_timestamp`. The harness passes programs a Clock
/// account, which `Clock::get()` reads, so the account is rewritten from the
/// changed clock.
fn warp_to_timestamp(test: &mut Test, unix_timestamp: i64) {
    test.runtime().sysvars.clock.unix_timestamp = unix_timestamp;
    let (key, clock) = test.runtime().sysvars.keyed_account_for_clock_sysvar();
    test.set(key, clock.owner, clock.lamports, clock.data);
}

/// The address of the market `admin` creates for a pair of tokens with the
/// number `market_id`. The admin's address and the number are both seeds, so
/// no other wallet can create a market at this address.
fn market_address(
    underlying_mint: &Address,
    quote_mint: &Address,
    admin: &Address,
    market_id: u64,
) -> Address {
    Address::find_program_address(
        &[
            b"market",
            underlying_mint.as_ref(),
            quote_mint.as_ref(),
            admin.as_ref(),
            &market_id.to_le_bytes(),
        ],
        &ID,
    )
    .0
}

/// Maria's market for a pair of tokens, the one every option in these tests
/// is written on.
fn marias_market_address(underlying_mint: &Address, quote_mint: &Address) -> Address {
    market_address(underlying_mint, quote_mint, &MARIA, MARKET_ID)
}

fn underlying_vault_address(market: &Address) -> Address {
    Address::find_program_address(&[b"underlying_vault", market.as_ref()], &ID).0
}

fn quote_vault_address(market: &Address) -> Address {
    Address::find_program_address(&[b"quote_vault", market.as_ref()], &ID).0
}

fn option_address(market: &Address, writer: &Address, id: u64) -> Address {
    Address::find_program_address(
        &[
            b"option",
            market.as_ref(),
            writer.as_ref(),
            &id.to_le_bytes(),
        ],
        &ID,
    )
    .0
}

/// A sent instruction's outcome, with the test it ran in so its effects can
/// be checked in a chain, as the 0.1.0 harness allowed.
struct Sent<'a> {
    test: &'a Test,
    outcome: Outcome,
}

impl Sent<'_> {
    fn succeeds(self) -> Self {
        Self {
            outcome: self.outcome.succeeds(),
            ..self
        }
    }

    fn fails(self, expected: impl Into<ProgramError>) -> Self {
        Self {
            outcome: self.outcome.fails(expected),
            ..self
        }
    }

    fn logs(&self) -> Vec<String> {
        self.outcome.logs()
    }

    fn has_tokens(self, key: Address, amount: u64) -> Self {
        assert_eq!(tokens(self.test, key), amount, "token balance of {key}");
        self
    }

    fn has_lamports(self, key: Address, lamports: u64) -> Self {
        assert_eq!(self.test.lamports(&key), lamports, "lamports of {key}");
        self
    }

    /// Solana's closed-account state: no lamports, no data, owned by the
    /// System Program.
    fn closes(self, key: Address) -> Self {
        assert_eq!(
            self.test.lamports(&key),
            0,
            "closed account still holds lamports"
        );
        assert!(
            self.test.data(&key).is_empty(),
            "closed account still holds data"
        );
        assert_eq!(
            self.test.owner(&key),
            SYSTEM,
            "closed account is not system-owned"
        );
        self
    }
}

/// Runs `instruction`. Every account an instruction names must exist in the
/// test, so an account the test does not know yet, such as a PDA an `init`
/// will create, is first added as an empty system account.
fn send<'t>(test: &'t mut Test, instruction: impl Into<Instruction>) -> Sent<'t> {
    let instruction = instruction.into();
    for meta in &instruction.accounts {
        if !exists(test, meta.pubkey) {
            test.set(meta.pubkey, SYSTEM, 0, vec![]);
        }
    }
    let outcome = test.run(instruction);
    Sent { test, outcome }
}

// The instructions, named and filled in as the 0.1.0 client builders were:
// each derives the PDAs and associated token accounts it needs from the
// values given, and converts into the program's `instruction(..)` with the
// accounts in field order.

struct InitializeMarketInstruction {
    admin: Address,
    underlying_mint: Address,
    quote_mint: Address,
    market_id: u64,
    fee_bps: u16,
}

impl From<InitializeMarketInstruction> for Instruction {
    fn from(ix: InitializeMarketInstruction) -> Self {
        let market = market_address(&ix.underlying_mint, &ix.quote_mint, &ix.admin, ix.market_id);
        quasar_options::initialize_market::instruction(
            (
                ix.admin,
                market,
                ix.underlying_mint,
                ix.quote_mint,
                underlying_vault_address(&market),
                quote_vault_address(&market),
                Token::ID,
                SYSTEM,
                Rent::ID,
            ),
            InitializeMarketArgs {
                market_id: ix.market_id,
                fee_bps: ix.fee_bps,
            },
        )
    }
}

/// A wallet's associated token account for `mint`.
fn associated_token_address(wallet: &Address, mint: &Address) -> Address {
    Address::find_program_address(
        &[wallet.as_ref(), Token::ID.as_ref(), mint.as_ref()],
        &AssociatedTokenProgram::ID,
    )
    .0
}

struct WriteOptionInstruction {
    writer: Address,
    underlying_mint: Address,
    quote_mint: Address,
    underlying_vault: Address,
    quote_vault: Address,
    writer_quote: Address,
    id: u64,
    kind: u8,
    underlying_amount: u64,
    strike_amount: u64,
    premium: u64,
    expiry: i64,
}

impl From<WriteOptionInstruction> for Instruction {
    fn from(ix: WriteOptionInstruction) -> Self {
        let market = marias_market_address(&ix.underlying_mint, &ix.quote_mint);
        quasar_options::write_option::instruction(
            (
                ix.writer,
                market,
                option_address(&market, &ix.writer, ix.id),
                ix.underlying_mint,
                ix.quote_mint,
                ix.underlying_vault,
                ix.quote_vault,
                associated_token_address(&ix.writer, &ix.underlying_mint),
                ix.writer_quote,
                Token::ID,
                AssociatedTokenProgram::ID,
                SYSTEM,
                Rent::ID,
            ),
            WriteOptionArgs {
                id: ix.id,
                kind: ix.kind,
                underlying_amount: ix.underlying_amount,
                strike_amount: ix.strike_amount,
                premium: ix.premium,
                expiry: ix.expiry,
            },
        )
    }
}

struct BuyOptionInstruction {
    buyer: Address,
    writer: Address,
    option_id_seed: u64,
    underlying_mint: Address,
    quote_mint: Address,
    quote_vault: Address,
    buyer_quote: Address,
    writer_quote: Address,
    kind: u8,
    underlying_amount: u64,
    strike_amount: u64,
    premium: u64,
    expiry: i64,
}

impl From<BuyOptionInstruction> for Instruction {
    fn from(ix: BuyOptionInstruction) -> Self {
        let market = marias_market_address(&ix.underlying_mint, &ix.quote_mint);
        quasar_options::buy_option::instruction(
            (
                ix.buyer,
                ix.writer,
                market,
                option_address(&market, &ix.writer, ix.option_id_seed),
                ix.underlying_mint,
                ix.quote_mint,
                ix.quote_vault,
                ix.buyer_quote,
                ix.writer_quote,
                Token::ID,
            ),
            BuyOptionArgs {
                kind: ix.kind,
                underlying_amount: ix.underlying_amount,
                strike_amount: ix.strike_amount,
                premium: ix.premium,
                expiry: ix.expiry,
            },
        )
    }
}

/// The accounts `cancel_option`, `reclaim_collateral` and `collect_proceeds`
/// share, in field order.
#[allow(clippy::too_many_arguments)]
fn writer_close_accounts(
    writer: Address,
    option_id_seed: u64,
    underlying_mint: Address,
    quote_mint: Address,
    underlying_vault: Address,
    quote_vault: Address,
    writer_quote: Address,
) -> (
    Address,
    Address,
    Address,
    Address,
    Address,
    Address,
    Address,
    Address,
    Address,
    Address,
    Address,
    Address,
) {
    let market = marias_market_address(&underlying_mint, &quote_mint);
    (
        writer,
        market,
        option_address(&market, &writer, option_id_seed),
        underlying_mint,
        quote_mint,
        underlying_vault,
        quote_vault,
        associated_token_address(&writer, &underlying_mint),
        writer_quote,
        Token::ID,
        AssociatedTokenProgram::ID,
        SYSTEM,
    )
}

struct CancelOptionInstruction {
    writer: Address,
    option_id_seed: u64,
    underlying_mint: Address,
    quote_mint: Address,
    underlying_vault: Address,
    quote_vault: Address,
    writer_quote: Address,
}

impl From<CancelOptionInstruction> for Instruction {
    fn from(ix: CancelOptionInstruction) -> Self {
        quasar_options::cancel_option::instruction(
            writer_close_accounts(
                ix.writer,
                ix.option_id_seed,
                ix.underlying_mint,
                ix.quote_mint,
                ix.underlying_vault,
                ix.quote_vault,
                ix.writer_quote,
            ),
            (),
        )
    }
}

struct ReclaimCollateralInstruction {
    writer: Address,
    option_id_seed: u64,
    underlying_mint: Address,
    quote_mint: Address,
    underlying_vault: Address,
    quote_vault: Address,
    writer_quote: Address,
}

impl From<ReclaimCollateralInstruction> for Instruction {
    fn from(ix: ReclaimCollateralInstruction) -> Self {
        quasar_options::reclaim_collateral::instruction(
            writer_close_accounts(
                ix.writer,
                ix.option_id_seed,
                ix.underlying_mint,
                ix.quote_mint,
                ix.underlying_vault,
                ix.quote_vault,
                ix.writer_quote,
            ),
            (),
        )
    }
}

struct CollectProceedsInstruction {
    writer: Address,
    option_id_seed: u64,
    underlying_mint: Address,
    quote_mint: Address,
    underlying_vault: Address,
    quote_vault: Address,
    writer_quote: Address,
}

impl From<CollectProceedsInstruction> for Instruction {
    fn from(ix: CollectProceedsInstruction) -> Self {
        quasar_options::collect_proceeds::instruction(
            writer_close_accounts(
                ix.writer,
                ix.option_id_seed,
                ix.underlying_mint,
                ix.quote_mint,
                ix.underlying_vault,
                ix.quote_vault,
                ix.writer_quote,
            ),
            (),
        )
    }
}

struct ExerciseOptionInstruction {
    holder: Address,
    writer: Address,
    option_id_seed: u64,
    underlying_mint: Address,
    quote_mint: Address,
    underlying_vault: Address,
    quote_vault: Address,
    holder_underlying: Address,
    holder_quote: Address,
}

impl From<ExerciseOptionInstruction> for Instruction {
    fn from(ix: ExerciseOptionInstruction) -> Self {
        let market = marias_market_address(&ix.underlying_mint, &ix.quote_mint);
        quasar_options::exercise_option::instruction(
            (
                ix.holder,
                ix.writer,
                market,
                option_address(&market, &ix.writer, ix.option_id_seed),
                ix.underlying_mint,
                ix.quote_mint,
                ix.underlying_vault,
                ix.quote_vault,
                ix.holder_underlying,
                ix.holder_quote,
                Token::ID,
            ),
            (),
        )
    }
}

struct CollectFeesInstruction {
    admin: Address,
    underlying_mint: Address,
    quote_mint: Address,
    underlying_vault: Address,
    quote_vault: Address,
    admin_quote: Address,
}

impl From<CollectFeesInstruction> for Instruction {
    fn from(ix: CollectFeesInstruction) -> Self {
        quasar_options::collect_fees::instruction(
            (
                ix.admin,
                marias_market_address(&ix.underlying_mint, &ix.quote_mint),
                ix.underlying_mint,
                ix.quote_mint,
                ix.underlying_vault,
                ix.quote_vault,
                ix.admin_quote,
                Token::ID,
            ),
            (),
        )
    }
}

struct Env {
    market: Address,
    underlying_vault: Address,
    quote_vault: Address,
}

/// A character with a wallet and both token accounts.
struct Person {
    wallet: Address,
    nvdax: Address,
    usdc: Address,
}

const fn person(wallet: Address, nvdax: Address, usdc: Address) -> Person {
    Person {
        wallet,
        nvdax,
        usdc,
    }
}

const ALICE_P: Person = person(ALICE, ALICE_NVDAX, ALICE_USDC);
const BOB_P: Person = person(BOB, BOB_NVDAX, BOB_USDC);
const CAROL_P: Person = person(CAROL, CAROL_NVDAX, CAROL_USDC);
const DAVE_P: Person = person(DAVE, DAVE_NVDAX, DAVE_USDC);
const MALLORY_P: Person = person(MALLORY, MALLORY_NVDAX, MALLORY_USDC);

fn add_person(test: &mut Test, who: &Person, nvdax: u64, usdc: u64) {
    add_person_without_nvdax_account(test, who, usdc);
    add_token_account(test, who.nvdax, NVDAX_MINT, who.wallet, nvdax);
}

/// A character with a wallet and a USDC account only, as a put writer who
/// has never held NVDAx would be. Nothing exists at `who.nvdax`.
fn add_person_without_nvdax_account(test: &mut Test, who: &Person, usdc: u64) {
    add_wallet(test, who.wallet);
    add_token_account(test, who.usdc, USDC_MINT, who.wallet, usdc);
}

/// `admin` opens market number `market_id` for NVDAx settled in `quote_mint`,
/// charging `fee_bps`. Any wallet can do this.
fn create_market<'t>(
    test: &'t mut Test,
    admin: Address,
    quote_mint: Address,
    market_id: u64,
    fee_bps: u16,
) -> Sent<'t> {
    send(
        test,
        InitializeMarketInstruction {
            admin,
            underlying_mint: NVDAX_MINT,
            quote_mint,
            market_id,
            fee_bps,
        },
    )
}

/// Maria opens the market the tests trade on.
fn initialize_market<'t>(test: &'t mut Test, fee_bps: u16, quote_mint: Address) -> Sent<'t> {
    create_market(test, MARIA, quote_mint, MARKET_ID, fee_bps)
}

/// Mints, the clock at `START_TIME`, Maria's wallet, and a venue at
/// `FEE_BPS`. Alice and Dave hold 5 NVDAx; everyone holds 1,000 USDC.
fn setup_with_fee(test: &mut Test, fee_bps: u16) -> Env {
    setup_with(test, fee_bps, true)
}

/// Like `setup`, but Carol has no NVDAx account at all.
fn setup_with_carol_holding_no_nvdax_account(test: &mut Test) -> Env {
    setup_with(test, FEE_BPS, false)
}

fn setup_with(test: &mut Test, fee_bps: u16, carol_has_nvdax_account: bool) -> Env {
    add_wallet(test, MARIA);
    add_token_account(test, MARIA_USDC, USDC_MINT, MARIA, 0);
    add_mint(test, NVDAX_MINT, MARIA, NVDAX_DECIMALS);
    add_mint(test, USDC_MINT, MARIA, USDC_DECIMALS);
    warp_to_timestamp(test, START_TIME);
    add_person(test, &ALICE_P, FIVE_NVDAX, STANDARD_USDC);
    add_person(test, &BOB_P, 0, STANDARD_USDC);
    if carol_has_nvdax_account {
        add_person(test, &CAROL_P, 0, STANDARD_USDC);
    } else {
        add_person_without_nvdax_account(test, &CAROL_P, STANDARD_USDC);
    }
    add_person(test, &DAVE_P, FIVE_NVDAX, STANDARD_USDC);
    add_person(test, &MALLORY_P, 0, STANDARD_USDC);
    initialize_market(test, fee_bps, USDC_MINT).succeeds();
    let market = marias_market_address(&NVDAX_MINT, &USDC_MINT);
    Env {
        market,
        underlying_vault: underlying_vault_address(&market),
        quote_vault: quote_vault_address(&market),
    }
}

fn setup(test: &mut Test) -> Env {
    setup_with_fee(test, FEE_BPS)
}

#[allow(clippy::too_many_arguments)]
fn write_option<'t>(
    test: &'t mut Test,
    env: &Env,
    writer: &Person,
    id: u64,
    kind: u8,
    underlying_amount: u64,
    strike_amount: u64,
    premium: u64,
    expiry: i64,
) -> Sent<'t> {
    send(
        test,
        WriteOptionInstruction {
            writer: writer.wallet,
            underlying_mint: NVDAX_MINT,
            quote_mint: USDC_MINT,
            underlying_vault: env.underlying_vault,
            quote_vault: env.quote_vault,
            writer_quote: writer.usdc,
            id,
            kind,
            underlying_amount,
            strike_amount,
            premium,
            expiry,
        },
    )
}

fn option_pda(env: &Env, writer: &Person, id: u64) -> Address {
    option_address(&env.market, &writer.wallet, id)
}

/// Alice's call, written and listed.
fn write_call(test: &mut Test, env: &Env) -> Address {
    write_option(
        test,
        env,
        &ALICE_P,
        CALL_ID,
        KIND_CALL,
        CALL_UNDERLYING,
        CALL_STRIKE_AMOUNT,
        CALL_PREMIUM,
        EXPIRY,
    )
    .succeeds();
    option_pda(env, &ALICE_P, CALL_ID)
}

/// Carol's put, written and listed.
fn write_put(test: &mut Test, env: &Env) -> Address {
    write_option(
        test,
        env,
        &CAROL_P,
        PUT_ID,
        KIND_PUT,
        PUT_UNDERLYING,
        PUT_STRIKE_AMOUNT,
        PUT_PREMIUM,
        EXPIRY,
    )
    .succeeds();
    option_pda(env, &CAROL_P, PUT_ID)
}

/// An option's five terms, as a buyer reads them before signing.
#[derive(Clone, Copy)]
struct Terms {
    kind: u8,
    underlying_amount: u64,
    strike_amount: u64,
    premium: u64,
    expiry: i64,
}

fn listed_terms(test: &Test, env: &Env, writer: &Person, id: u64) -> Terms {
    let state = test.read::<OptionContract>(&option_pda(env, writer, id));
    Terms {
        kind: state.kind,
        underlying_amount: state.underlying_amount,
        strike_amount: state.strike_amount,
        premium: state.premium,
        expiry: state.expiry,
    }
}

/// Buy at the terms the option is listed with now.
fn buy_option<'t>(
    test: &'t mut Test,
    env: &Env,
    buyer: &Person,
    writer: &Person,
    id: u64,
) -> Sent<'t> {
    let terms = listed_terms(test, env, writer, id);
    buy_option_with_terms(test, env, buyer, writer, id, terms)
}

fn buy_instruction(
    env: &Env,
    buyer: &Person,
    writer: &Person,
    id: u64,
    terms: Terms,
) -> BuyOptionInstruction {
    BuyOptionInstruction {
        buyer: buyer.wallet,
        writer: writer.wallet,
        option_id_seed: id,
        underlying_mint: NVDAX_MINT,
        quote_mint: USDC_MINT,
        quote_vault: env.quote_vault,
        buyer_quote: buyer.usdc,
        writer_quote: writer.usdc,
        kind: terms.kind,
        underlying_amount: terms.underlying_amount,
        strike_amount: terms.strike_amount,
        premium: terms.premium,
        expiry: terms.expiry,
    }
}

/// Buy agreeing to `terms`: the terms the buyer saw, which the option may no
/// longer have by the time the purchase lands.
fn buy_option_with_terms<'t>(
    test: &'t mut Test,
    env: &Env,
    buyer: &Person,
    writer: &Person,
    id: u64,
    terms: Terms,
) -> Sent<'t> {
    send(test, buy_instruction(env, buyer, writer, id, terms))
}

fn cancel_option<'t>(test: &'t mut Test, env: &Env, writer: &Person, id: u64) -> Sent<'t> {
    send(
        test,
        CancelOptionInstruction {
            writer: writer.wallet,
            option_id_seed: id,
            underlying_mint: NVDAX_MINT,
            quote_mint: USDC_MINT,
            underlying_vault: env.underlying_vault,
            quote_vault: env.quote_vault,
            writer_quote: writer.usdc,
        },
    )
}

fn exercise_option<'t>(
    test: &'t mut Test,
    env: &Env,
    holder: &Person,
    writer: &Person,
    id: u64,
) -> Sent<'t> {
    send(
        test,
        ExerciseOptionInstruction {
            holder: holder.wallet,
            writer: writer.wallet,
            option_id_seed: id,
            underlying_mint: NVDAX_MINT,
            quote_mint: USDC_MINT,
            underlying_vault: env.underlying_vault,
            quote_vault: env.quote_vault,
            holder_underlying: holder.nvdax,
            holder_quote: holder.usdc,
        },
    )
}

fn collect_proceeds<'t>(test: &'t mut Test, env: &Env, writer: &Person, id: u64) -> Sent<'t> {
    send(
        test,
        CollectProceedsInstruction {
            writer: writer.wallet,
            option_id_seed: id,
            underlying_mint: NVDAX_MINT,
            quote_mint: USDC_MINT,
            underlying_vault: env.underlying_vault,
            quote_vault: env.quote_vault,
            writer_quote: writer.usdc,
        },
    )
}

fn reclaim_collateral<'t>(test: &'t mut Test, env: &Env, writer: &Person, id: u64) -> Sent<'t> {
    send(
        test,
        ReclaimCollateralInstruction {
            writer: writer.wallet,
            option_id_seed: id,
            underlying_mint: NVDAX_MINT,
            quote_mint: USDC_MINT,
            underlying_vault: env.underlying_vault,
            quote_vault: env.quote_vault,
            writer_quote: writer.usdc,
        },
    )
}

fn collect_fees<'t>(
    test: &'t mut Test,
    env: &Env,
    admin: Address,
    admin_quote: Address,
) -> Sent<'t> {
    send(
        test,
        CollectFeesInstruction {
            admin,
            underlying_mint: NVDAX_MINT,
            quote_mint: USDC_MINT,
            underlying_vault: env.underlying_vault,
            quote_vault: env.quote_vault,
            admin_quote,
        },
    )
}

/// The token authority of a token account: bytes 32..64 of the SPL Token
/// account layout.
fn token_authority(test: &Test, token_account: Address) -> Address {
    Address::try_from(&test.data(&token_account)[32..64]).unwrap()
}

/// The custody invariant: each vault holds exactly what the market owes.
fn assert_vaults_match_ledger(test: &Test, env: &Env) {
    let market = test.read::<Market>(&env.market);
    assert_eq!(
        tokens(test, env.underlying_vault),
        market.underlying_owed,
        "underlying vault must hold exactly the underlying owed"
    );
    assert_eq!(
        tokens(test, env.quote_vault),
        market.quote_owed + market.fees_owed,
        "quote vault must hold exactly the quote owed plus the fees owed"
    );
}

/// How many CPIs the transaction's one instruction made: each one logs a
/// `Program <id> invoke [2]` line. `buy_option` calls no program but the
/// token program, so for a purchase this is the number of token transfers.
fn cpi_count(outcome: &Sent) -> usize {
    outcome
        .logs()
        .iter()
        .filter(|log| log.ends_with("invoke [2]"))
        .count()
}

// ===========================================================================
// The call: write, buy, exercise, collect
// ===========================================================================

/// The market account itself is the token authority of both vaults: there is
/// no separate signer, so every transfer out of a vault is signed with the
/// market's own seeds.
#[test]
fn market_owns_both_vaults() {
    let test = &mut new_test();
    let env = setup(test);
    assert_eq!(token_authority(test, env.underlying_vault), env.market);
    assert_eq!(token_authority(test, env.quote_vault), env.market);
}

/// Alice writes a covered call on her 5 NVDAx. The whole 5 NVDAx moves into
/// the vault at once; the option is listed for a 25 USDC premium.
#[test]
fn write_call_moves_underlying_into_vault() {
    let test = &mut new_test();
    let env = setup(test);
    let option = write_call(test, &env);

    assert_eq!(tokens(test, ALICE_NVDAX), 0);
    assert_eq!(tokens(test, env.underlying_vault), FIVE_NVDAX);
    let state = test.read::<OptionContract>(&option);
    assert_eq!(state.writer, ALICE);
    assert_eq!(state.holder, Address::default());
    assert_eq!(state.kind, KIND_CALL);
    assert_eq!(state.status, STATUS_LISTED);
    assert_eq!(state.underlying_amount, CALL_UNDERLYING);
    assert_eq!(state.strike_amount, CALL_STRIKE_AMOUNT);
    assert_eq!(state.premium, CALL_PREMIUM);
    assert_eq!(state.expiry, EXPIRY);
    assert_eq!(test.read::<Market>(&env.market).underlying_owed, FIVE_NVDAX);
    assert_vaults_match_ledger(test, &env);
}

/// Bob buys the option. He pays 25 USDC: 1% (0.25 USDC) to the venue, the rest
/// straight to Alice, as two transfers. The 5 NVDAx do not move.
#[test]
fn buy_option_pays_the_premium_minus_the_fee() {
    let test = &mut new_test();
    let env = setup(test);
    let option = write_call(test, &env);

    let fee = 250_000; // 0.25 USDC
    let purchase = buy_option(test, &env, &BOB_P, &ALICE_P, CALL_ID)
        .succeeds()
        .has_tokens(BOB_USDC, STANDARD_USDC - CALL_PREMIUM)
        .has_tokens(ALICE_USDC, STANDARD_USDC + CALL_PREMIUM - fee)
        .has_tokens(env.quote_vault, fee);
    // One transfer to Alice, one to the vault.
    assert_eq!(cpi_count(&purchase), 2);
    // The underlying vault is not part of a buy, and did not move.
    assert_eq!(tokens(test, env.underlying_vault), FIVE_NVDAX);

    let state = test.read::<OptionContract>(&option);
    assert_eq!(state.holder, BOB);
    assert_eq!(state.status, STATUS_HELD);
    assert_eq!(test.read::<Market>(&env.market).fees_owed, fee);
    assert_vaults_match_ledger(test, &env);
}

/// A premium that is not a multiple of the rate: 10.000001 USDC at 1% is a
/// fee of 0.100001 USDC, 0.10000001 rounded up to the minor unit, and the
/// writer receives the premium minus the fee. The venue, not the writer,
/// takes the rounding unit.
#[test]
fn fee_rounds_up_and_the_writer_takes_the_remainder() {
    let test = &mut new_test();
    let env = setup(test);
    let premium = 10 * ONE_USDC + 1;
    write_option(
        test,
        &env,
        &ALICE_P,
        CALL_ID,
        KIND_CALL,
        CALL_UNDERLYING,
        CALL_STRIKE_AMOUNT,
        premium,
        EXPIRY,
    )
    .succeeds();

    let fee = 100_001; // 0.100001 USDC
    buy_option(test, &env, &BOB_P, &ALICE_P, CALL_ID)
        .succeeds()
        .has_tokens(BOB_USDC, STANDARD_USDC - premium)
        .has_tokens(ALICE_USDC, STANDARD_USDC + premium - fee)
        .has_tokens(env.quote_vault, fee);
    assert_eq!(test.read::<Market>(&env.market).fees_owed, fee);
    assert_vaults_match_ledger(test, &env);
}

/// NVIDIA rallies past the strike offchain, so Bob exercises: he pays the
/// strike, 5 x 180 = 900 USDC, into the vault and takes the 5 NVDAx.
#[test]
fn exercise_call_swaps_the_strike_for_the_underlying() {
    let test = &mut new_test();
    let env = setup(test);
    let option = write_call(test, &env);
    buy_option(test, &env, &BOB_P, &ALICE_P, CALL_ID).succeeds();

    exercise_option(test, &env, &BOB_P, &ALICE_P, CALL_ID)
        .succeeds()
        .has_tokens(BOB_NVDAX, FIVE_NVDAX)
        .has_tokens(BOB_USDC, STANDARD_USDC - CALL_PREMIUM - CALL_STRIKE_AMOUNT)
        .has_tokens(env.underlying_vault, 0)
        .has_tokens(env.quote_vault, CALL_STRIKE_AMOUNT + 250_000);

    let market = test.read::<Market>(&env.market);
    assert_eq!(market.underlying_owed, 0);
    assert_eq!(market.quote_owed, CALL_STRIKE_AMOUNT);
    assert_eq!(
        test.read::<OptionContract>(&option).status,
        STATUS_EXERCISED
    );
    assert_vaults_match_ledger(test, &env);
}

/// Alice collects the 900 USDC Bob paid, and the option closes.
#[test]
fn collect_proceeds_pays_the_writer_and_closes_the_option() {
    let test = &mut new_test();
    let env = setup(test);
    let option = write_call(test, &env);
    buy_option(test, &env, &BOB_P, &ALICE_P, CALL_ID).succeeds();
    exercise_option(test, &env, &BOB_P, &ALICE_P, CALL_ID).succeeds();

    collect_proceeds(test, &env, &ALICE_P, CALL_ID)
        .succeeds()
        .has_tokens(
            ALICE_USDC,
            STANDARD_USDC + CALL_STRIKE_AMOUNT + CALL_PREMIUM - 250_000,
        )
        .has_tokens(ALICE_NVDAX, 0)
        .closes(option);

    let market = test.read::<Market>(&env.market);
    assert_eq!(market.quote_owed, 0);
    assert_eq!(market.fees_owed, 250_000);
    assert_vaults_match_ledger(test, &env);
}

/// Maria sweeps the venue's fee. Only the 0.25 USDC of fees leaves the
/// vault; the strike payment sitting beside it stays owed to Alice.
#[test]
fn collect_fees_pays_only_the_fees_owed() {
    let test = &mut new_test();
    let env = setup(test);
    write_call(test, &env);
    buy_option(test, &env, &BOB_P, &ALICE_P, CALL_ID).succeeds();
    exercise_option(test, &env, &BOB_P, &ALICE_P, CALL_ID).succeeds();

    collect_fees(test, &env, MARIA, MARIA_USDC)
        .succeeds()
        .has_tokens(MARIA_USDC, 250_000)
        .has_tokens(env.quote_vault, CALL_STRIKE_AMOUNT);
    assert_eq!(test.read::<Market>(&env.market).fees_owed, 0);
    assert_vaults_match_ledger(test, &env);

    // Nothing left to sweep.
    collect_fees(test, &env, MARIA, MARIA_USDC).fails(OptionsError::NothingToCollect);
}

// ===========================================================================
// The put, and the option that expires unexercised
// ===========================================================================

/// Carol writes a cash-secured put on 5 NVDAx at a 150 strike: 750 USDC of
/// collateral. Dave buys it for 20 USDC, then delivers his 5 NVDAx for the 750 USDC.
#[test]
fn put_lifecycle_delivers_the_underlying_for_the_strike() {
    let test = &mut new_test();
    let env = setup(test);
    let option = write_put(test, &env);
    let collateral = PUT_STRIKE_AMOUNT;
    assert_eq!(tokens(test, CAROL_USDC), STANDARD_USDC - collateral);
    assert_eq!(tokens(test, env.quote_vault), collateral);
    assert_vaults_match_ledger(test, &env);

    let fee = 200_000; // 1% of 20 USDC
    buy_option(test, &env, &DAVE_P, &CAROL_P, PUT_ID)
        .succeeds()
        .has_tokens(CAROL_USDC, STANDARD_USDC - collateral + PUT_PREMIUM - fee)
        .has_tokens(DAVE_USDC, STANDARD_USDC - PUT_PREMIUM);
    assert_vaults_match_ledger(test, &env);

    exercise_option(test, &env, &DAVE_P, &CAROL_P, PUT_ID)
        .succeeds()
        .has_tokens(DAVE_NVDAX, 0)
        .has_tokens(DAVE_USDC, STANDARD_USDC - PUT_PREMIUM + collateral)
        .has_tokens(env.underlying_vault, FIVE_NVDAX)
        .has_tokens(env.quote_vault, fee);
    let market = test.read::<Market>(&env.market);
    assert_eq!(market.underlying_owed, FIVE_NVDAX);
    assert_eq!(market.quote_owed, 0);
    assert_vaults_match_ledger(test, &env);

    collect_proceeds(test, &env, &CAROL_P, PUT_ID)
        .succeeds()
        .has_tokens(CAROL_NVDAX, FIVE_NVDAX)
        .closes(option);
    assert_eq!(test.read::<Market>(&env.market).underlying_owed, 0);
    assert_vaults_match_ledger(test, &env);
}

/// Bob never exercises. Once the expiry passes, Alice takes her 5 NVDAx back
/// and keeps the premium.
#[test]
fn reclaim_collateral_after_expiry_returns_it_to_the_writer() {
    let test = &mut new_test();
    let env = setup(test);
    let option = write_call(test, &env);
    buy_option(test, &env, &BOB_P, &ALICE_P, CALL_ID).succeeds();

    warp_to_timestamp(test, EXPIRY);
    reclaim_collateral(test, &env, &ALICE_P, CALL_ID)
        .succeeds()
        .has_tokens(ALICE_NVDAX, FIVE_NVDAX)
        .has_tokens(ALICE_USDC, STANDARD_USDC + CALL_PREMIUM - 250_000)
        .closes(option);
    // Bob is not part of the reclaim: he is left with nothing to claim.
    assert_eq!(tokens(test, BOB_USDC), STANDARD_USDC - CALL_PREMIUM);
    assert_eq!(test.read::<Market>(&env.market).underlying_owed, 0);
    assert_vaults_match_ledger(test, &env);
}

/// Dave never exercises: the week passes above the 150 strike. At expiry
/// Carol takes her 750 USDC of collateral back, keeping the 19.80 USDC of
/// premium, and the option closes with its rent back to her. Dave keeps his
/// 5 NVDAx and is out the 20 USDC he paid; the venue's 0.20 USDC fee stays in
/// the vault for Maria.
#[test]
fn reclaim_collateral_after_expiry_returns_the_strike_to_the_put_writer() {
    let test = &mut new_test();
    let env = setup(test);
    let option = write_put(test, &env);
    buy_option(test, &env, &DAVE_P, &CAROL_P, PUT_ID).succeeds();
    let fee = 200_000; // 1% of 20 USDC
    let carol_lamports_before = test.lamports(&CAROL);

    warp_to_timestamp(test, EXPIRY);
    reclaim_collateral(test, &env, &CAROL_P, PUT_ID)
        .succeeds()
        .has_tokens(CAROL_USDC, STANDARD_USDC + PUT_PREMIUM - fee)
        .has_tokens(CAROL_NVDAX, 0)
        .has_tokens(env.quote_vault, fee)
        .has_tokens(env.underlying_vault, 0)
        .closes(option);
    assert_eq!(tokens(test, DAVE_USDC), STANDARD_USDC - PUT_PREMIUM);
    assert_eq!(tokens(test, DAVE_NVDAX), FIVE_NVDAX);
    assert!(
        test.lamports(&CAROL) > carol_lamports_before,
        "the option's rent must return to the writer"
    );
    let market = test.read::<Market>(&env.market);
    assert_eq!(market.quote_owed, 0);
    assert_eq!(market.underlying_owed, 0);
    assert_eq!(market.fees_owed, fee);
    assert_vaults_match_ledger(test, &env);
}

/// Carol has never held NVDAx, so she has no NVDAx account. Writing the put
/// creates it at her expense: her lamports pay the option's rent and the new
/// account's rent, and nothing else. Dave buys, never exercises, and at
/// expiry Carol reclaims her 750 USDC; the option's rent comes back to her to
/// the lamport.
#[test]
fn put_writer_without_an_underlying_account_writes_and_reclaims() {
    let test = &mut new_test();
    let env = setup_with_carol_holding_no_nvdax_account(test);
    assert!(!exists(test, CAROL_NVDAX));
    let carol_lamports_before_write = test.lamports(&CAROL);

    let option = write_put(test, &env);

    let nvdax_account_rent = test.lamports(&CAROL_NVDAX);
    let option_rent = test.lamports(&option);
    assert!(nvdax_account_rent > 0);
    assert_eq!(tokens(test, CAROL_NVDAX), 0);
    assert_eq!(token_authority(test, CAROL_NVDAX), CAROL);
    assert_eq!(
        test.lamports(&CAROL),
        carol_lamports_before_write - option_rent - nvdax_account_rent
    );
    assert_eq!(tokens(test, CAROL_USDC), STANDARD_USDC - PUT_STRIKE_AMOUNT);
    assert_eq!(tokens(test, env.quote_vault), PUT_STRIKE_AMOUNT);
    assert_vaults_match_ledger(test, &env);

    buy_option(test, &env, &DAVE_P, &CAROL_P, PUT_ID).succeeds();
    let fee = 200_000; // 1% of 20 USDC
    warp_to_timestamp(test, EXPIRY);
    let carol_lamports_before_reclaim = test.lamports(&CAROL);

    reclaim_collateral(test, &env, &CAROL_P, PUT_ID)
        .succeeds()
        .has_tokens(CAROL_USDC, STANDARD_USDC + PUT_PREMIUM - fee)
        .has_tokens(CAROL_NVDAX, 0)
        .has_tokens(env.quote_vault, fee)
        .has_lamports(CAROL, carol_lamports_before_reclaim + option_rent)
        .closes(option);
    assert_eq!(tokens(test, DAVE_USDC), STANDARD_USDC - PUT_PREMIUM);
    assert_eq!(tokens(test, DAVE_NVDAX), FIVE_NVDAX);
    let market = test.read::<Market>(&env.market);
    assert_eq!(market.quote_owed, 0);
    assert_eq!(market.underlying_owed, 0);
    assert_eq!(market.fees_owed, fee);
    assert_vaults_match_ledger(test, &env);
}

/// Carol, with no NVDAx account, writes a put nobody buys and withdraws it.
/// Her 750 USDC comes back, and the option closes with its rent back to her
/// to the lamport.
#[test]
fn put_writer_without_an_underlying_account_writes_and_cancels() {
    let test = &mut new_test();
    let env = setup_with_carol_holding_no_nvdax_account(test);
    assert!(!exists(test, CAROL_NVDAX));

    let option = write_put(test, &env);
    assert_eq!(tokens(test, CAROL_NVDAX), 0);
    let option_rent = test.lamports(&option);
    let carol_lamports_before_cancel = test.lamports(&CAROL);

    cancel_option(test, &env, &CAROL_P, PUT_ID)
        .succeeds()
        .has_tokens(CAROL_USDC, STANDARD_USDC)
        .has_tokens(CAROL_NVDAX, 0)
        .has_tokens(env.quote_vault, 0)
        .has_lamports(CAROL, carol_lamports_before_cancel + option_rent)
        .closes(option);
    assert_eq!(test.read::<Market>(&env.market).quote_owed, 0);
    assert_vaults_match_ledger(test, &env);
}

// ===========================================================================
// The expiry boundary, from both sides
// ===========================================================================

/// The holder may exercise while now < expiry: one second before, yes; at
/// expiry, no.
#[test]
fn exercise_is_allowed_up_to_but_not_at_expiry() {
    let test = &mut new_test();
    let env = setup(test);
    write_call(test, &env);
    buy_option(test, &env, &BOB_P, &ALICE_P, CALL_ID).succeeds();

    warp_to_timestamp(test, EXPIRY);
    exercise_option(test, &env, &BOB_P, &ALICE_P, CALL_ID).fails(OptionsError::OptionExpired);

    warp_to_timestamp(test, EXPIRY - 1);
    exercise_option(test, &env, &BOB_P, &ALICE_P, CALL_ID).succeeds();
}

/// The writer may reclaim once now >= expiry, and not one second earlier.
#[test]
fn reclaim_is_refused_before_expiry() {
    let test = &mut new_test();
    let env = setup(test);
    write_call(test, &env);
    buy_option(test, &env, &BOB_P, &ALICE_P, CALL_ID).succeeds();

    warp_to_timestamp(test, EXPIRY - 1);
    reclaim_collateral(test, &env, &ALICE_P, CALL_ID).fails(OptionsError::OptionNotExpired);

    warp_to_timestamp(test, EXPIRY);
    reclaim_collateral(test, &env, &ALICE_P, CALL_ID).succeeds();
}

/// An expired option cannot be bought.
#[test]
fn buy_is_refused_after_expiry() {
    let test = &mut new_test();
    let env = setup(test);
    write_call(test, &env);
    warp_to_timestamp(test, EXPIRY);
    buy_option(test, &env, &BOB_P, &ALICE_P, CALL_ID).fails(OptionsError::OptionExpired);
}

// ===========================================================================
// Cancel: the writer's exit from an unsold option
// ===========================================================================

#[test]
fn cancel_unsold_option_returns_the_collateral() {
    let test = &mut new_test();
    let env = setup(test);
    let option = write_call(test, &env);

    cancel_option(test, &env, &ALICE_P, CALL_ID)
        .succeeds()
        .has_tokens(ALICE_NVDAX, FIVE_NVDAX)
        .has_tokens(env.underlying_vault, 0)
        .closes(option);
    assert_vaults_match_ledger(test, &env);
}

/// An unsold option that expired is still the writer's to cancel.
#[test]
fn cancel_unsold_option_works_after_expiry() {
    let test = &mut new_test();
    let env = setup(test);
    write_put(test, &env);
    warp_to_timestamp(test, EXPIRY + SECONDS_PER_DAY);
    cancel_option(test, &env, &CAROL_P, PUT_ID)
        .succeeds()
        .has_tokens(CAROL_USDC, STANDARD_USDC);
    assert_eq!(test.read::<Market>(&env.market).quote_owed, 0);
    assert_vaults_match_ledger(test, &env);
}

/// Once sold, the collateral belongs to the deal.
#[test]
fn cancel_is_refused_once_sold() {
    let test = &mut new_test();
    let env = setup(test);
    write_call(test, &env);
    buy_option(test, &env, &BOB_P, &ALICE_P, CALL_ID).succeeds();
    cancel_option(test, &env, &ALICE_P, CALL_ID).fails(OptionsError::OptionNotListed);
    assert_eq!(tokens(test, env.underlying_vault), FIVE_NVDAX);
}

// ===========================================================================
// Who may do what
// ===========================================================================

#[test]
fn buy_is_refused_once_sold() {
    let test = &mut new_test();
    let env = setup(test);
    let option = write_call(test, &env);
    buy_option(test, &env, &BOB_P, &ALICE_P, CALL_ID).succeeds();
    buy_option(test, &env, &CAROL_P, &ALICE_P, CALL_ID).fails(OptionsError::OptionNotListed);
    assert_eq!(test.read::<OptionContract>(&option).holder, BOB);
}

/// The switched-option attack: Bob reads Alice's call and signs a purchase at
/// those terms. Before it lands, Alice cancels and writes a new option at the
/// same address (the same `id`) on worse terms: a higher premium, fewer
/// shares, a higher strike, or a sooner expiry. Each time, Bob's purchase is
/// refused with `OptionTermsChanged`, and no USDC moves.
#[test]
fn buy_option_refuses_a_switched_option() {
    let test = &mut new_test();
    let env = setup(test);
    let option = write_call(test, &env);
    let seen = listed_terms(test, &env, &ALICE_P, CALL_ID);

    let switches = [
        Terms {
            premium: 2 * CALL_PREMIUM,
            ..seen
        },
        Terms {
            underlying_amount: ONE_NVDAX,
            ..seen
        },
        Terms {
            strike_amount: CALL_STRIKE_AMOUNT + 100 * ONE_USDC,
            ..seen
        },
        Terms {
            expiry: seen.expiry - SECONDS_PER_DAY,
            ..seen
        },
    ];
    for switched in switches {
        cancel_option(test, &env, &ALICE_P, CALL_ID).succeeds();
        write_option(
            test,
            &env,
            &ALICE_P,
            CALL_ID,
            switched.kind,
            switched.underlying_amount,
            switched.strike_amount,
            switched.premium,
            switched.expiry,
        )
        .succeeds();

        buy_option_with_terms(test, &env, &BOB_P, &ALICE_P, CALL_ID, seen)
            .fails(OptionsError::OptionTermsChanged);
        assert_eq!(tokens(test, BOB_USDC), STANDARD_USDC);
        assert_eq!(tokens(test, ALICE_USDC), STANDARD_USDC);
        assert_eq!(tokens(test, env.quote_vault), 0);
        let state = test.read::<OptionContract>(&option);
        assert_eq!(state.status, STATUS_LISTED);
        assert_eq!(state.holder, Address::default());
        assert_eq!(test.read::<Market>(&env.market).fees_owed, 0);
        assert_vaults_match_ledger(test, &env);
    }
}

/// The kind switch: Bob reads Alice's call and signs a purchase at those
/// terms. Before it lands, Alice cancels and writes a put at the same address
/// (the same `id`) with every amount and the expiry unchanged, so only the
/// kind differs. A put would hand Bob the right to sell 5 NVDAx for 900 USDC,
/// not to buy them. Bob's purchase is refused with `OptionTermsChanged`, and
/// no USDC moves: Alice's 900 USDC of put collateral stays in the vault.
#[test]
fn buy_option_refuses_a_call_switched_to_a_put() {
    let test = &mut new_test();
    let env = setup(test);
    let option = write_call(test, &env);
    let seen = listed_terms(test, &env, &ALICE_P, CALL_ID);
    assert_eq!(seen.kind, KIND_CALL);

    cancel_option(test, &env, &ALICE_P, CALL_ID).succeeds();
    write_option(
        test,
        &env,
        &ALICE_P,
        CALL_ID,
        KIND_PUT,
        seen.underlying_amount,
        seen.strike_amount,
        seen.premium,
        seen.expiry,
    )
    .succeeds();
    assert_eq!(option_pda(&env, &ALICE_P, CALL_ID), option);
    assert_eq!(test.read::<OptionContract>(&option).kind, KIND_PUT);

    buy_option_with_terms(test, &env, &BOB_P, &ALICE_P, CALL_ID, seen)
        .fails(OptionsError::OptionTermsChanged);
    assert_eq!(tokens(test, BOB_USDC), STANDARD_USDC);
    assert_eq!(tokens(test, ALICE_USDC), STANDARD_USDC - CALL_STRIKE_AMOUNT);
    assert_eq!(tokens(test, ALICE_NVDAX), FIVE_NVDAX);
    assert_eq!(tokens(test, env.quote_vault), CALL_STRIKE_AMOUNT);
    assert_eq!(tokens(test, env.underlying_vault), 0);
    let state = test.read::<OptionContract>(&option);
    assert_eq!(state.status, STATUS_LISTED);
    assert_eq!(state.holder, Address::default());
    assert_eq!(test.read::<Market>(&env.market).fees_owed, 0);
    assert_vaults_match_ledger(test, &env);
}

/// A purchase whose terms match the option's goes through: Bob, reading the
/// rewritten option at a 50 USDC premium, buys it at that premium, paying
/// 0.50 USDC to the venue and 49.50 USDC to Alice.
#[test]
fn buy_option_succeeds_when_the_terms_match() {
    let test = &mut new_test();
    let env = setup(test);
    let option = write_call(test, &env);
    cancel_option(test, &env, &ALICE_P, CALL_ID).succeeds();
    let premium = 2 * CALL_PREMIUM;
    write_option(
        test,
        &env,
        &ALICE_P,
        CALL_ID,
        KIND_CALL,
        CALL_UNDERLYING,
        CALL_STRIKE_AMOUNT,
        premium,
        EXPIRY,
    )
    .succeeds();
    let seen = listed_terms(test, &env, &ALICE_P, CALL_ID);
    assert_eq!(seen.premium, premium);

    let fee = 500_000; // 0.50 USDC
    buy_option_with_terms(test, &env, &BOB_P, &ALICE_P, CALL_ID, seen)
        .succeeds()
        .has_tokens(BOB_USDC, STANDARD_USDC - premium)
        .has_tokens(ALICE_USDC, STANDARD_USDC + premium - fee)
        .has_tokens(env.quote_vault, fee);
    let state = test.read::<OptionContract>(&option);
    assert_eq!(state.holder, BOB);
    assert_eq!(state.status, STATUS_HELD);
    assert_eq!(test.read::<Market>(&env.market).fees_owed, fee);
    assert_vaults_match_ledger(test, &env);
}

/// A writer cannot buy their own option: their address would sit in the `buyer`
/// and `writer` slots at once, so the runtime hands the program the second as
/// a duplicate of the first, and Quasar's account parsing refuses the
/// duplicate with `DuplicateAccount` before any handler code runs,
/// whichever of their token accounts the premium is paid from. The option
/// stays listed and no USDC moves.
#[test]
fn writer_cannot_buy_their_own_option() {
    let test = &mut new_test();
    let env = setup(test);
    let option = write_call(test, &env);
    buy_option(test, &env, &ALICE_P, &ALICE_P, CALL_ID).fails(Error::DuplicateAccount);

    add_token_account(test, ALICE_OTHER_USDC, USDC_MINT, ALICE, STANDARD_USDC);
    let alice_from_other_account = person(ALICE, ALICE_NVDAX, ALICE_OTHER_USDC);
    buy_option(test, &env, &alice_from_other_account, &ALICE_P, CALL_ID)
        .fails(Error::DuplicateAccount);
    assert_eq!(test.read::<OptionContract>(&option).status, STATUS_LISTED);
    assert_eq!(tokens(test, ALICE_USDC), STANDARD_USDC);
    assert_eq!(tokens(test, ALICE_OTHER_USDC), STANDARD_USDC);
    assert_eq!(test.read::<Market>(&env.market).fees_owed, 0);
}

/// A buyer cannot route the premium to their own account by passing it as
/// the writer's.
#[test]
fn buy_refuses_a_premium_account_the_writer_does_not_own() {
    let test = &mut new_test();
    let env = setup(test);
    write_call(test, &env);
    let terms = listed_terms(test, &env, &ALICE_P, CALL_ID);
    let mut instruction: Instruction =
        buy_instruction(&env, &BOB_P, &ALICE_P, CALL_ID, terms).into();
    // Account order matches the `#[derive(Accounts)]` struct: writer_quote is
    // the last account before the token program.
    let writer_quote_index = instruction
        .accounts
        .iter()
        .position(|meta| meta.pubkey == ALICE_USDC)
        .unwrap();
    instruction.accounts[writer_quote_index].pubkey = MALLORY_USDC;
    send(test, instruction).fails(OptionsError::InvalidParameter);
    assert_eq!(tokens(test, MALLORY_USDC), STANDARD_USDC);
}

/// Only the holder can exercise: an unsold option has no holder, and a stranger
/// is not the holder of a sold one. Both refusals are the option's
/// `has_one(holder)` constraint.
#[test]
fn exercise_is_refused_for_anyone_but_the_holder() {
    let test = &mut new_test();
    let env = setup(test);
    write_call(test, &env);
    // Unsold: the holder field is all zeroes, which no signer can match.
    exercise_option(test, &env, &MALLORY_P, &ALICE_P, CALL_ID).fails(Error::HasOne);
    buy_option(test, &env, &BOB_P, &ALICE_P, CALL_ID).succeeds();
    exercise_option(test, &env, &MALLORY_P, &ALICE_P, CALL_ID).fails(Error::HasOne);
    assert_eq!(tokens(test, env.underlying_vault), FIVE_NVDAX);
}

/// Proceeds exist only after exercise, and only the writer may collect them.
#[test]
fn collect_proceeds_needs_an_exercised_option_and_the_writer() {
    let test = &mut new_test();
    let env = setup(test);
    write_call(test, &env);
    buy_option(test, &env, &BOB_P, &ALICE_P, CALL_ID).succeeds();
    collect_proceeds(test, &env, &ALICE_P, CALL_ID).fails(OptionsError::OptionNotExercised);

    exercise_option(test, &env, &BOB_P, &ALICE_P, CALL_ID).succeeds();
    // A non-writer's signature derives a different option PDA: an address
    // nobody created, so the runtime hands the program an empty account owned
    // by the system program, and Quasar refuses to read it as an
    // `OptionContract` before the handler runs. Quasar 0.2.0 checks the
    // account's length before its owner, so the error is `DataLength`
    // (0.1.0 reported `IllegalOwner`); the account is the empty one owned by
    // the System Program.
    let bobs_option = option_pda(&env, &BOB_P, CALL_ID);
    collect_proceeds(test, &env, &BOB_P, CALL_ID).fails(Error::DataLength);
    assert_eq!(test.owner(&bobs_option), SYSTEM);
    assert_eq!(tokens(test, env.quote_vault), CALL_STRIKE_AMOUNT + 250_000);
}

/// An exercised option has no collateral left to reclaim, whatever the clock
/// says.
#[test]
fn reclaim_is_refused_after_exercise() {
    let test = &mut new_test();
    let env = setup(test);
    write_call(test, &env);
    buy_option(test, &env, &BOB_P, &ALICE_P, CALL_ID).succeeds();
    exercise_option(test, &env, &BOB_P, &ALICE_P, CALL_ID).succeeds();
    warp_to_timestamp(test, EXPIRY + 1);
    reclaim_collateral(test, &env, &ALICE_P, CALL_ID).fails(OptionsError::OptionNotHeld);
}

#[test]
fn collect_fees_is_refused_for_anyone_but_the_admin() {
    let test = &mut new_test();
    let env = setup(test);
    write_call(test, &env);
    buy_option(test, &env, &BOB_P, &ALICE_P, CALL_ID).succeeds();
    collect_fees(test, &env, MALLORY, MALLORY_USDC).fails(Error::HasOne);
    assert_eq!(test.read::<Market>(&env.market).fees_owed, 250_000);
}

// ===========================================================================
// Parameter validation
// ===========================================================================

#[test]
fn write_option_rejects_zero_amounts_and_a_free_premium() {
    let test = &mut new_test();
    let env = setup(test);
    let attempts = [
        (0, CALL_STRIKE_AMOUNT, CALL_PREMIUM),
        (CALL_UNDERLYING, 0, CALL_PREMIUM),
        (CALL_UNDERLYING, CALL_STRIKE_AMOUNT, 0),
    ];
    for (offset, (underlying_amount, strike_amount, premium)) in attempts.into_iter().enumerate() {
        write_option(
            test,
            &env,
            &ALICE_P,
            10 + offset as u64,
            KIND_CALL,
            underlying_amount,
            strike_amount,
            premium,
            EXPIRY,
        )
        .fails(OptionsError::InvalidParameter);
    }
    assert_eq!(tokens(test, ALICE_NVDAX), FIVE_NVDAX);
}

#[test]
fn write_option_rejects_an_unknown_kind() {
    let test = &mut new_test();
    let env = setup(test);
    write_option(
        test,
        &env,
        &ALICE_P,
        20,
        2,
        CALL_UNDERLYING,
        CALL_STRIKE_AMOUNT,
        CALL_PREMIUM,
        EXPIRY,
    )
    .fails(OptionsError::InvalidParameter);
}

/// An expiry at or before now would be an option nobody could ever exercise.
#[test]
fn write_option_rejects_an_expiry_that_has_passed() {
    let test = &mut new_test();
    let env = setup(test);
    for expiry in [START_TIME, START_TIME - SECONDS_PER_DAY] {
        write_option(
            test,
            &env,
            &ALICE_P,
            30,
            KIND_CALL,
            CALL_UNDERLYING,
            CALL_STRIKE_AMOUNT,
            CALL_PREMIUM,
            expiry,
        )
        .fails(OptionsError::ExpiryInPast);
    }
}

#[test]
fn initialize_market_rejects_a_full_fee() {
    let test = &mut new_test();
    add_wallet(test, MARIA);
    add_mint(test, NVDAX_MINT, MARIA, NVDAX_DECIMALS);
    add_mint(test, USDC_MINT, MARIA, USDC_DECIMALS);
    initialize_market(test, 10_000, USDC_MINT).fails(OptionsError::InvalidParameter);
}

/// One mint on both sides is refused before the handler's own check runs: the
/// runtime hands the program the second slot as a duplicate of the first, and
/// Quasar's account parsing refuses it with `DuplicateAccount`.
#[test]
fn initialize_market_rejects_the_same_mint_on_both_sides() {
    let test = &mut new_test();
    add_wallet(test, MARIA);
    add_mint(test, NVDAX_MINT, MARIA, NVDAX_DECIMALS);
    initialize_market(test, FEE_BPS, NVDAX_MINT).fails(Error::DuplicateAccount);
}

// ===========================================================================
// Anyone can create a market
// ===========================================================================

/// Maria and Mallory each open a market for NVDAx/USDC with the same number.
/// Mallory goes first and sets a 99.99% fee. The admin's address is part of a
/// market's address, so Mallory's market is at a different address from the
/// one Maria's writers and buyers expect, and Maria's market still opens
/// there with her as admin and her fee.
#[test]
fn two_wallets_each_create_a_market_for_the_same_pair() {
    let test = &mut new_test();
    add_wallet(test, MARIA);
    add_wallet(test, MALLORY);
    add_mint(test, NVDAX_MINT, MARIA, NVDAX_DECIMALS);
    add_mint(test, USDC_MINT, MARIA, USDC_DECIMALS);
    let marias_market = market_address(&NVDAX_MINT, &USDC_MINT, &MARIA, MARKET_ID);
    let mallorys_market = market_address(&NVDAX_MINT, &USDC_MINT, &MALLORY, MARKET_ID);
    assert_ne!(marias_market, mallorys_market);

    create_market(test, MALLORY, USDC_MINT, MARKET_ID, 9_999).succeeds();
    create_market(test, MARIA, USDC_MINT, MARKET_ID, FEE_BPS).succeeds();

    let marias_state = test.read::<Market>(&marias_market);
    assert_eq!(marias_state.admin, MARIA);
    assert_eq!(marias_state.market_id, MARKET_ID);
    assert_eq!(marias_state.fee_bps, FEE_BPS);
    let mallorys_state = test.read::<Market>(&mallorys_market);
    assert_eq!(mallorys_state.admin, MALLORY);
    assert_eq!(mallorys_state.market_id, MARKET_ID);
    assert_eq!(mallorys_state.fee_bps, 9_999);
}

/// Mallory cannot open a market at the address of Maria's. She signs
/// `initialize_market` as admin but passes the address Maria's market would
/// have. The program derives the market's address from the signer, so the
/// address does not match and the instruction is refused.
#[test]
fn a_market_cannot_be_created_at_another_wallets_address() {
    let test = &mut new_test();
    add_wallet(test, MARIA);
    add_wallet(test, MALLORY);
    add_mint(test, NVDAX_MINT, MARIA, NVDAX_DECIMALS);
    add_mint(test, USDC_MINT, MARIA, USDC_DECIMALS);
    let marias_market = market_address(&NVDAX_MINT, &USDC_MINT, &MARIA, MARKET_ID);

    let instruction: Instruction = quasar_options::initialize_market::instruction(
        (
            MALLORY,
            marias_market,
            NVDAX_MINT,
            USDC_MINT,
            underlying_vault_address(&marias_market),
            quote_vault_address(&marias_market),
            Token::ID,
            SYSTEM,
            Rent::ID,
        ),
        InitializeMarketArgs {
            market_id: MARKET_ID,
            fee_bps: 9_999,
        },
    );
    send(test, instruction).fails(ProgramError::InvalidSeeds);
    assert!(
        test.lamports(&marias_market) == 0 && test.data(&marias_market).is_empty(),
        "Mallory created a market at Maria's address"
    );

    initialize_market(test, FEE_BPS, USDC_MINT).succeeds();
    assert_eq!(test.read::<Market>(&marias_market).admin, MARIA);
}

/// The number is part of the market's address too, so Maria can run a second
/// market for the same pair, here one with a zero fee, beside her first.
#[test]
fn one_wallet_creates_a_second_market_for_the_same_pair() {
    let test = &mut new_test();
    let env = setup(test);
    let second_market = market_address(&NVDAX_MINT, &USDC_MINT, &MARIA, MARKET_ID + 1);
    assert_ne!(second_market, env.market);

    create_market(test, MARIA, USDC_MINT, MARKET_ID + 1, 0).succeeds();

    let first_state = test.read::<Market>(&env.market);
    assert_eq!(first_state.market_id, MARKET_ID);
    assert_eq!(first_state.fee_bps, FEE_BPS);
    let second_state = test.read::<Market>(&second_market);
    assert_eq!(second_state.admin, MARIA);
    assert_eq!(second_state.market_id, MARKET_ID + 1);
    assert_eq!(second_state.fee_bps, 0);
    assert_ne!(second_state.underlying_vault, first_state.underlying_vault);
    assert_ne!(second_state.quote_vault, first_state.quote_vault);
}

/// A market can be created once. Maria's second `initialize_market` with the
/// same tokens and the same number names an account that already exists, so
/// the System Program refuses to create it, and the fee she set first stays.
#[test]
fn creating_the_same_market_twice_is_refused() {
    let test = &mut new_test();
    let env = setup(test);
    create_market(test, MARIA, USDC_MINT, MARKET_ID, 9_999)
        .fails(ProgramError::Custom(ACCOUNT_ALREADY_IN_USE));
    assert_eq!(test.read::<Market>(&env.market).fee_bps, FEE_BPS);
}

/// Opening her own market for the pair gives Mallory no power over Maria's.
/// Bob pays a premium on Maria's market, which leaves 0.25 USDC of fees
/// there. Mallory, admin of her own market, tries to sweep them and is
/// refused, because she is not the admin recorded in Maria's market.
#[test]
fn admin_of_one_market_cannot_collect_the_fees_of_another() {
    let test = &mut new_test();
    let env = setup(test);
    create_market(test, MALLORY, USDC_MINT, MARKET_ID, FEE_BPS).succeeds();
    write_call(test, &env);
    buy_option(test, &env, &BOB_P, &ALICE_P, CALL_ID).succeeds();

    collect_fees(test, &env, MALLORY, MALLORY_USDC)
        .fails(Error::HasOne)
        .has_tokens(MALLORY_USDC, STANDARD_USDC);
    assert_eq!(test.read::<Market>(&env.market).fees_owed, 250_000);
}

/// A venue run at cost is a valid choice: with a zero fee the writer
/// receives the whole premium in one transfer, and `buy_option` makes no
/// fee transfer at all rather than one for zero.
#[test]
fn zero_fee_venue_pays_the_writer_the_whole_premium() {
    let test = &mut new_test();
    let env = setup_with_fee(test, 0);
    write_call(test, &env);
    let purchase = buy_option(test, &env, &BOB_P, &ALICE_P, CALL_ID)
        .succeeds()
        .has_tokens(ALICE_USDC, STANDARD_USDC + CALL_PREMIUM);
    // The transfer to Alice, and nothing to the vault.
    assert_eq!(cpi_count(&purchase), 1);
    assert_eq!(test.read::<Market>(&env.market).fees_owed, 0);
    assert_vaults_match_ledger(test, &env);
}
