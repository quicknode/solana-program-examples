//! quasar-test integration tests. They drive the real program instructions
//! end-to-end: initialize the config, create an event, add outcomes, open
//! betting, place bets, settle, and claim, asserting onchain state and token
//! balances at each step.

use {
    quasar_betting_market::{
        AddOutcomeArgs, ID, InitializeConfigArgs, InitializeEventArgs, PlaceBetArgs,
        SettleEventArgs,
        errors::BettingError,
        state::{Bet, Config, Event, EventStatus},
    },
    quasar_lang::{
        Address,
        client::Instruction,
        sysvar::{Rent, SysvarData},
        wrapper::ProgramId,
        zeropod::ArrayString,
    },
    quasar_spl::token::Token,
    quasar_test::{Outcome, Test},
    solana_program_option::COption,
    solana_program_pack::Pack,
    spl_token_interface::state::{Account as TokenAccount, AccountState, Mint},
};

// Deterministic addresses keep tests independent of discovery order.
const SYSTEM: Address = Address::new_from_array([0; 32]);
const ADMIN: Address = Address::new_from_array([1; 32]);
const FEE_RECIPIENT: Address = Address::new_from_array([2; 32]);
const TOKEN_MINT: Address = Address::new_from_array([3; 32]);
const FEE_RECIPIENT_TOKEN: Address = Address::new_from_array([4; 32]);
const BETTOR_A: Address = Address::new_from_array([5; 32]);
const BETTOR_B: Address = Address::new_from_array([6; 32]);
const TOKEN_A: Address = Address::new_from_array([7; 32]);
const TOKEN_B: Address = Address::new_from_array([8; 32]);
const ATTACKER: Address = Address::new_from_array([9; 32]);
const BETTOR_C: Address = Address::new_from_array([10; 32]);
const TOKEN_C: Address = Address::new_from_array([11; 32]);

const FEE_BPS: u16 = 100; // 1%
const DECIMALS: u8 = 6;
const STARTING_TOKENS: u64 = 1_000;
const EVENT_ID: u64 = 1;
/// A wallet's starting balance, 10 SOL.
const WALLET_LAMPORTS: u64 = 10_000_000_000;

// A fixed unix timestamp the clock is set to before anything is written, so
// the betting window is deterministic: it closes a week later.
const START_TIME: i64 = 1_750_000_000;
const SECONDS_PER_DAY: i64 = 24 * 60 * 60;
const BETTING_CLOSES_AT: i64 = START_TIME + 7 * SECONDS_PER_DAY;

fn config_address() -> Address {
    Address::find_program_address(&[b"config"], &ID).0
}

fn event_address_of(event_id: u64) -> Address {
    Address::find_program_address(&[b"event", &event_id.to_le_bytes()], &ID).0
}

fn event_address() -> Address {
    event_address_of(EVENT_ID)
}

fn vault_address(event: &Address) -> Address {
    Address::find_program_address(&[b"vault", event.as_ref()], &ID).0
}

fn outcome_address(event: &Address, index: u8) -> Address {
    Address::find_program_address(&[b"outcome", event.as_ref(), &[index]], &ID).0
}

fn bet_address(outcome: &Address, bettor: &Address) -> Address {
    Address::find_program_address(&[b"bet", outcome.as_ref(), bettor.as_ref()], &ID).0
}

fn add_wallet(test: &mut Test, key: Address) {
    test.set(key, SYSTEM, WALLET_LAMPORTS, vec![]);
}

fn add_mint(test: &mut Test, key: Address, authority: Address, supply: u64, decimals: u8) {
    let mut data = vec![0; Mint::LEN];
    Mint {
        mint_authority: COption::Some(authority),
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

fn tokens(test: &Test, key: Address) -> u64 {
    TokenAccount::unpack(test.data(&key))
        .expect("a token account")
        .amount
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

/// Set the clock to `unix_timestamp`. The harness passes programs a Clock
/// account, which `Clock::get()` reads, so the account is rewritten from the
/// changed clock.
fn warp_to_timestamp(test: &mut Test, unix_timestamp: i64) {
    test.runtime().sysvars.clock.unix_timestamp = unix_timestamp;
    let (key, clock) = test.runtime().sysvars.keyed_account_for_clock_sysvar();
    test.set(key, clock.owner, clock.lamports, clock.data);
}

/// Runs `instruction`. Every account an instruction names must exist in the
/// test, so an account the test does not know yet, such as a PDA an `init`
/// will create, is first added as an empty system account.
fn send(test: &mut Test, instruction: impl Into<Instruction>) -> Outcome {
    let instruction = instruction.into();
    for meta in &instruction.accounts {
        if !test.state().iter().any(|(known, ..)| *known == meta.pubkey) {
            test.set(meta.pubkey, SYSTEM, 0, vec![]);
        }
    }
    test.run(instruction)
}

// The instructions, named and filled in as the 0.1.0 client builders were:
// each derives the PDAs it needs from the seed values given, and converts
// into the program's `instruction(..)` with the accounts in field order.

struct InitializeConfigInstruction {
    admin: Address,
    token_mint: Address,
    program_data: Address,
    default_fee_bps: u16,
    fee_recipient: Address,
}

impl From<InitializeConfigInstruction> for Instruction {
    fn from(ix: InitializeConfigInstruction) -> Self {
        quasar_betting_market::initialize_config::instruction(
            (
                ix.admin,
                ix.token_mint,
                config_address(),
                ix.program_data,
                Rent::ID,
                Token::ID,
                SYSTEM,
            ),
            InitializeConfigArgs {
                default_fee_bps: ix.default_fee_bps,
                fee_recipient: ix.fee_recipient,
            },
        )
    }
}

struct InitializeEventInstruction {
    admin: Address,
    token_mint: Address,
    event_id: u64,
    betting_closes_at: i64,
    description: String,
}

impl From<InitializeEventInstruction> for Instruction {
    fn from(ix: InitializeEventInstruction) -> Self {
        let event = event_address_of(ix.event_id);
        quasar_betting_market::initialize_event::instruction(
            (
                ix.admin,
                config_address(),
                ix.token_mint,
                event,
                vault_address(&event),
                Rent::ID,
                Token::ID,
                SYSTEM,
            ),
            InitializeEventArgs {
                event_id: ix.event_id,
                betting_closes_at: ix.betting_closes_at,
                description: ArrayString::try_from(ix.description.as_str())
                    .expect("at most 200 bytes"),
            },
        )
    }
}

struct AddOutcomeInstruction {
    admin: Address,
    event_event_id_seed: u64,
    event_outcome_count_seed: u8,
    label: String,
}

impl From<AddOutcomeInstruction> for Instruction {
    fn from(ix: AddOutcomeInstruction) -> Self {
        let event = event_address_of(ix.event_event_id_seed);
        quasar_betting_market::add_outcome::instruction(
            (
                ix.admin,
                config_address(),
                event,
                outcome_address(&event, ix.event_outcome_count_seed),
                Rent::ID,
                SYSTEM,
            ),
            AddOutcomeArgs {
                label: ArrayString::try_from(ix.label.as_str()).expect("at most 64 bytes"),
            },
        )
    }
}

struct OpenBettingInstruction {
    admin: Address,
    event_event_id_seed: u64,
}

impl From<OpenBettingInstruction> for Instruction {
    fn from(ix: OpenBettingInstruction) -> Self {
        quasar_betting_market::open_betting::instruction(
            (
                ix.admin,
                config_address(),
                event_address_of(ix.event_event_id_seed),
            ),
            (),
        )
    }
}

struct PlaceBetInstruction {
    bettor: Address,
    token_mint: Address,
    event_event_id_seed: u64,
    outcome_index_seed: u8,
    bettor_token_account: Address,
    amount: u64,
}

impl From<PlaceBetInstruction> for Instruction {
    fn from(ix: PlaceBetInstruction) -> Self {
        let event = event_address_of(ix.event_event_id_seed);
        let outcome = outcome_address(&event, ix.outcome_index_seed);
        quasar_betting_market::place_bet::instruction(
            (
                ix.bettor,
                config_address(),
                ix.token_mint,
                event,
                outcome,
                ix.bettor_token_account,
                vault_address(&event),
                bet_address(&outcome, &ix.bettor),
                Rent::ID,
                Token::ID,
                SYSTEM,
            ),
            PlaceBetArgs { amount: ix.amount },
        )
    }
}

struct SettleEventInstruction {
    admin: Address,
    token_mint: Address,
    event_event_id_seed: u64,
    fee_recipient_token_account: Address,
    winning_outcome_index: u8,
}

impl From<SettleEventInstruction> for Instruction {
    fn from(ix: SettleEventInstruction) -> Self {
        let event = event_address_of(ix.event_event_id_seed);
        quasar_betting_market::settle_event::instruction(
            (
                ix.admin,
                config_address(),
                ix.token_mint,
                event,
                outcome_address(&event, ix.winning_outcome_index),
                vault_address(&event),
                ix.fee_recipient_token_account,
                Token::ID,
            ),
            SettleEventArgs {
                winning_outcome_index: ix.winning_outcome_index,
            },
        )
    }
}

struct ClaimWinningsInstruction {
    bettor: Address,
    token_mint: Address,
    event_event_id_seed: u64,
    bet: Address,
    bettor_token_account: Address,
}

impl From<ClaimWinningsInstruction> for Instruction {
    fn from(ix: ClaimWinningsInstruction) -> Self {
        let event = event_address_of(ix.event_event_id_seed);
        quasar_betting_market::claim_winnings::instruction(
            (
                ix.bettor,
                ix.token_mint,
                event,
                ix.bet,
                ix.bettor_token_account,
                vault_address(&event),
                Token::ID,
            ),
            (),
        )
    }
}

struct ClaimRefundInstruction {
    bettor: Address,
    token_mint: Address,
    event_event_id_seed: u64,
    bet: Address,
    bettor_token_account: Address,
}

impl From<ClaimRefundInstruction> for Instruction {
    fn from(ix: ClaimRefundInstruction) -> Self {
        let event = event_address_of(ix.event_event_id_seed);
        quasar_betting_market::claim_refund::instruction(
            (
                ix.bettor,
                ix.token_mint,
                event,
                ix.bet,
                ix.bettor_token_account,
                vault_address(&event),
                Token::ID,
            ),
            (),
        )
    }
}

struct CloseLosingBetInstruction {
    bettor: Address,
    event_event_id_seed: u64,
    bet: Address,
}

impl From<CloseLosingBetInstruction> for Instruction {
    fn from(ix: CloseLosingBetInstruction) -> Self {
        quasar_betting_market::close_losing_bet::instruction(
            (ix.bettor, event_address_of(ix.event_event_id_seed), ix.bet),
            (),
        )
    }
}

struct CancelEventInstruction {
    admin: Address,
    event_event_id_seed: u64,
}

impl From<CancelEventInstruction> for Instruction {
    fn from(ix: CancelEventInstruction) -> Self {
        quasar_betting_market::cancel_event::instruction(
            (
                ix.admin,
                config_address(),
                event_address_of(ix.event_event_id_seed),
            ),
            (),
        )
    }
}

struct CloseOutcomeInstruction {
    admin: Address,
    event_event_id_seed: u64,
    outcome_index_seed: u8,
}

impl From<CloseOutcomeInstruction> for Instruction {
    fn from(ix: CloseOutcomeInstruction) -> Self {
        let event = event_address_of(ix.event_event_id_seed);
        quasar_betting_market::close_outcome::instruction(
            (
                ix.admin,
                config_address(),
                event,
                outcome_address(&event, ix.outcome_index_seed),
            ),
            (),
        )
    }
}

struct CloseEventInstruction {
    admin: Address,
    token_mint: Address,
    event_event_id_seed: u64,
    fee_recipient_token_account: Address,
}

impl From<CloseEventInstruction> for Instruction {
    fn from(ix: CloseEventInstruction) -> Self {
        let event = event_address_of(ix.event_event_id_seed);
        quasar_betting_market::close_event::instruction(
            (
                ix.admin,
                config_address(),
                ix.token_mint,
                event,
                vault_address(&event),
                ix.fee_recipient_token_account,
                Token::ID,
            ),
            (),
        )
    }
}

/// The loader that owns every upgradeable program and its `ProgramData`
/// account.
const UPGRADEABLE_LOADER_ID: Address =
    Address::from_str_const("BPFLoaderUpgradeab1e11111111111111111111111");

/// The `ProgramData` account the loader keeps for this program.
fn program_data_address() -> Address {
    Address::find_program_address(&[ID.as_ref()], &UPGRADEABLE_LOADER_ID).0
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

/// Set the clock to `START_TIME` and register the admin, the stake mint, and
/// the fee recipient's token account. `ADMIN` deployed the program, so it is
/// the upgrade authority and the only wallet that can create the config.
fn world_without_config(test: &mut Test) {
    test.add_elf(Token::ID, Test::spl_token_elf());
    warp_to_timestamp(test, START_TIME);
    add_wallet(test, ADMIN);
    add_program_data(test, ADMIN);
    add_mint(test, TOKEN_MINT, ADMIN, 0, DECIMALS);
    add_token_account(test, FEE_RECIPIENT_TOKEN, TOKEN_MINT, FEE_RECIPIENT, 0);
}

/// Everything in `world_without_config`, then initialize the config.
fn base_world(test: &mut Test) {
    world_without_config(test);
    send(
        test,
        InitializeConfigInstruction {
            admin: ADMIN,
            token_mint: TOKEN_MINT,
            program_data: program_data_address(),
            default_fee_bps: FEE_BPS,
            fee_recipient: FEE_RECIPIENT,
        },
    )
    .succeeds();
}

/// Maria (`ADMIN`) deployed the program, so she is its upgrade authority.
/// Before she has created the config, Mallory (`ATTACKER`) calls
/// `initialize_config` with herself as the signer and as the fee recipient.
/// The config can only be created once and its admin alone settles every
/// event, so if the first caller could create it Mallory would choose the
/// winning outcome of every event for good. Only the upgrade authority may
/// create it.
#[test]
fn only_the_upgrade_authority_can_create_the_config() {
    let test = &mut Test::new(ID, "quasar_betting_market");
    world_without_config(test);
    add_wallet(test, ATTACKER);
    let config = config_address();

    send(
        test,
        InitializeConfigInstruction {
            admin: ATTACKER,
            token_mint: TOKEN_MINT,
            program_data: program_data_address(),
            default_fee_bps: FEE_BPS,
            fee_recipient: ATTACKER,
        },
    )
    .fails(BettingError::NotUpgradeAuthority);
    assert!(
        test.data(&config).is_empty() && test.lamports(&config) == 0,
        "Mallory created the config"
    );

    // Maria creates the config and is recorded as the admin.
    send(
        test,
        InitializeConfigInstruction {
            admin: ADMIN,
            token_mint: TOKEN_MINT,
            program_data: program_data_address(),
            default_fee_bps: FEE_BPS,
            fee_recipient: FEE_RECIPIENT,
        },
    )
    .succeeds();
    assert_eq!(test.read::<Config>(&config).admin, ADMIN);
}

#[test]
fn initialize_config_records_admin_mint_and_fee() {
    let test = &mut Test::new(ID, "quasar_betting_market");
    base_world(test);

    let config = config_address();
    let state = test.read::<Config>(&config);
    assert_eq!(state.admin, ADMIN, "admin");
    assert_eq!(state.token_mint, TOKEN_MINT, "token_mint");
    assert_eq!(state.fee_recipient, FEE_RECIPIENT, "fee_recipient");
    assert_eq!(state.default_fee_bps, FEE_BPS, "default_fee_bps");
}

/// Full parimutuel flow: two bettors stake on opposing outcomes, the admin
/// settles to the larger pool, the winner claims stake + share of the losing
/// pool (net of the 1% fee), and the loser closes their worthless bet.
///
/// A stakes 100 on outcome 0; B stakes 300 on outcome 1; outcome 1 wins.
/// losing_pool = 100, fee = 1, distributable = 99. B's winnings = 300*99/300 =
/// 99, payout = 399. Fee recipient gets 1. Vault ends empty.
#[test]
fn full_lifecycle_settles_and_pays_the_winner() {
    let test = &mut Test::new(ID, "quasar_betting_market");
    base_world(test);
    add_wallet(test, BETTOR_A);
    add_wallet(test, BETTOR_B);
    add_token_account(test, TOKEN_A, TOKEN_MINT, BETTOR_A, STARTING_TOKENS);
    add_token_account(test, TOKEN_B, TOKEN_MINT, BETTOR_B, STARTING_TOKENS);

    let event = event_address();
    let vault = vault_address(&event);
    let outcome0 = outcome_address(&event, 0);
    let outcome1 = outcome_address(&event, 1);
    let bet_a = bet_address(&outcome0, &BETTOR_A);
    let bet_b = bet_address(&outcome1, &BETTOR_B);

    const STAKE_A: u64 = 100;
    const STAKE_B: u64 = 300;
    const FEE: u64 = 1; // ceil(100 * 100 / 10000) = 1, exact
    const PAYOUT_B: u64 = STAKE_B + 99; // stake + winnings(99)

    send(
        test,
        InitializeEventInstruction {
            admin: ADMIN,
            token_mint: TOKEN_MINT,
            event_id: EVENT_ID,
            betting_closes_at: BETTING_CLOSES_AT,
            description: "Team A vs Team B".to_string(),
        },
    )
    .succeeds();
    send(
        test,
        AddOutcomeInstruction {
            admin: ADMIN,
            event_event_id_seed: EVENT_ID,
            event_outcome_count_seed: 0,
            label: "Team A".to_string(),
        },
    )
    .succeeds();
    send(
        test,
        AddOutcomeInstruction {
            admin: ADMIN,
            event_event_id_seed: EVENT_ID,
            event_outcome_count_seed: 1,
            label: "Team B".to_string(),
        },
    )
    .succeeds();
    send(
        test,
        OpenBettingInstruction {
            admin: ADMIN,
            event_event_id_seed: EVENT_ID,
        },
    )
    .succeeds();
    send(
        test,
        PlaceBetInstruction {
            bettor: BETTOR_A,
            token_mint: TOKEN_MINT,
            event_event_id_seed: EVENT_ID,
            outcome_index_seed: 0,
            bettor_token_account: TOKEN_A,
            amount: STAKE_A,
        },
    )
    .succeeds();
    send(
        test,
        PlaceBetInstruction {
            bettor: BETTOR_B,
            token_mint: TOKEN_MINT,
            event_event_id_seed: EVENT_ID,
            outcome_index_seed: 1,
            bettor_token_account: TOKEN_B,
            amount: STAKE_B,
        },
    )
    .succeeds();
    // Nothing closes before settlement.
    send(
        test,
        CloseLosingBetInstruction {
            bettor: BETTOR_A,
            event_event_id_seed: EVENT_ID,
            bet: bet_a,
        },
    )
    .fails(BettingError::EventNotSettled);
    // Betting has closed, so the event can be settled.
    warp_to_timestamp(test, BETTING_CLOSES_AT);
    send(
        test,
        SettleEventInstruction {
            admin: ADMIN,
            token_mint: TOKEN_MINT,
            event_event_id_seed: EVENT_ID,
            fee_recipient_token_account: FEE_RECIPIENT_TOKEN,
            winning_outcome_index: 1,
        },
    )
    .succeeds();
    // A winning bet is not closed as a loser, and a losing bet has nothing to
    // claim.
    send(
        test,
        CloseLosingBetInstruction {
            bettor: BETTOR_B,
            event_event_id_seed: EVENT_ID,
            bet: bet_b,
        },
    )
    .fails(BettingError::BetWon);
    send(
        test,
        ClaimWinningsInstruction {
            bettor: BETTOR_A,
            token_mint: TOKEN_MINT,
            event_event_id_seed: EVENT_ID,
            bet: bet_a,
            bettor_token_account: TOKEN_A,
        },
    )
    .fails(BettingError::NothingToClaim);
    send(
        test,
        ClaimWinningsInstruction {
            bettor: BETTOR_B,
            token_mint: TOKEN_MINT,
            event_event_id_seed: EVENT_ID,
            bet: bet_b,
            bettor_token_account: TOKEN_B,
        },
    )
    .succeeds();
    assert_closed(test, bet_b);
    send(
        test,
        CloseLosingBetInstruction {
            bettor: BETTOR_A,
            event_event_id_seed: EVENT_ID,
            bet: bet_a,
        },
    )
    .succeeds();
    assert_closed(test, bet_a);

    // Event settled with the recorded figures.
    let event_state = test.read::<Event>(&event);
    assert_eq!(
        event_state.status,
        EventStatus::Settled as u8,
        "status settled"
    );
    assert_eq!(event_state.winning_outcome_index, 1, "winning index");
    assert_eq!(event_state.winning_pool, STAKE_B, "winning pool");
    assert_eq!(event_state.distributable_losing_pool, 99, "distributable");

    // Token movements.
    assert_eq!(tokens(test, FEE_RECIPIENT_TOKEN), FEE);
    assert_eq!(tokens(test, TOKEN_B), STARTING_TOKENS - STAKE_B + PAYOUT_B);
    assert_eq!(tokens(test, TOKEN_A), STARTING_TOKENS - STAKE_A);
    assert_eq!(tokens(test, vault), 0, "vault drained");
}

/// A cancelled event refunds each bettor their exact stake, and once every
/// refund is taken the admin closes the outcomes and the event.
#[test]
fn cancelled_event_refunds_the_exact_stake() {
    let test = &mut Test::new(ID, "quasar_betting_market");
    base_world(test);
    add_bettor(test, BETTOR_A, TOKEN_A);
    add_bettor(test, BETTOR_B, TOKEN_B);

    let event = event_address();
    let vault = vault_address(&event);
    let outcome0 = outcome_address(&event, 0);
    let outcome1 = outcome_address(&event, 1);
    let bet = bet_address(&outcome0, &BETTOR_A);
    let bet_b = bet_address(&outcome1, &BETTOR_B);

    const STAKE: u64 = 250;

    send(
        test,
        InitializeEventInstruction {
            admin: ADMIN,
            token_mint: TOKEN_MINT,
            event_id: EVENT_ID,
            betting_closes_at: BETTING_CLOSES_AT,
            description: "Team A vs Team B".to_string(),
        },
    )
    .succeeds();
    send(
        test,
        AddOutcomeInstruction {
            admin: ADMIN,
            event_event_id_seed: EVENT_ID,
            event_outcome_count_seed: 0,
            label: "Team A".to_string(),
        },
    )
    .succeeds();
    send(
        test,
        AddOutcomeInstruction {
            admin: ADMIN,
            event_event_id_seed: EVENT_ID,
            event_outcome_count_seed: 1,
            label: "Team B".to_string(),
        },
    )
    .succeeds();
    send(
        test,
        OpenBettingInstruction {
            admin: ADMIN,
            event_event_id_seed: EVENT_ID,
        },
    )
    .succeeds();
    send(
        test,
        PlaceBetInstruction {
            bettor: BETTOR_A,
            token_mint: TOKEN_MINT,
            event_event_id_seed: EVENT_ID,
            outcome_index_seed: 0,
            bettor_token_account: TOKEN_A,
            amount: STAKE,
        },
    )
    .succeeds();
    send(test, bet_on(BETTOR_B, TOKEN_B, 1, STAKE)).succeeds();
    send(
        test,
        CancelEventInstruction {
            admin: ADMIN,
            event_event_id_seed: EVENT_ID,
        },
    )
    .succeeds();
    send(
        test,
        ClaimRefundInstruction {
            bettor: BETTOR_A,
            token_mint: TOKEN_MINT,
            event_event_id_seed: EVENT_ID,
            bet,
            bettor_token_account: TOKEN_A,
        },
    )
    .succeeds();
    assert_closed(test, bet);

    assert_eq!(
        test.read::<Event>(&event).status,
        EventStatus::Cancelled as u8
    );
    // The bettor got their exact stake back and the bet closed.
    assert_eq!(tokens(test, TOKEN_A), STARTING_TOKENS);

    // B's refund is still outstanding, so the event's accounts stay.
    send(test, close_outcome(ADMIN, 0)).fails(BettingError::BetsStillOpen);
    assert_eq!(test.read::<Event>(&event).open_bets, 1);

    send(
        test,
        ClaimRefundInstruction {
            bettor: BETTOR_B,
            token_mint: TOKEN_MINT,
            event_event_id_seed: EVENT_ID,
            bet: bet_b,
            bettor_token_account: TOKEN_B,
        },
    )
    .succeeds();
    assert_closed(test, bet_b);
    assert_eq!(tokens(test, TOKEN_B), STARTING_TOKENS);
    assert_eq!(tokens(test, vault), 0);

    // With every stake refunded the admin closes the outcomes and the event.
    // The vault was empty, so the fee recipient receives nothing.
    assert_eq!(test.read::<Event>(&event).open_bets, 0);
    let vault_balance_at_close = close_outcomes_and_event(test, 2);
    assert_eq!(vault_balance_at_close, 0);
    assert_eq!(tokens(test, FEE_RECIPIENT_TOKEN), 0);
}

/// Only the config admin may create an event, or add an outcome to one.
#[test]
fn initialize_event_rejects_a_non_admin_signer() {
    let test = &mut Test::new(ID, "quasar_betting_market");
    base_world(test);
    add_wallet(test, ATTACKER);

    send(
        test,
        InitializeEventInstruction {
            admin: ATTACKER,
            token_mint: TOKEN_MINT,
            event_id: EVENT_ID,
            betting_closes_at: BETTING_CLOSES_AT,
            description: "Team A vs Team B".to_string(),
        },
    )
    .fails(BettingError::Unauthorized);

    // Nor can anyone but the admin add an outcome to the admin's draft.
    draft_event(test, &["Glowbugs 3", "The Quiet Floor"]);
    send(
        test,
        AddOutcomeInstruction {
            admin: ATTACKER,
            event_event_id_seed: EVENT_ID,
            event_outcome_count_seed: 2,
            label: "Late entry".to_string(),
        },
    )
    .fails(BettingError::Unauthorized);
}

/// Create the event and add `labels` as its outcomes, leaving it a draft.
fn draft_event(test: &mut Test, labels: &[&str]) {
    send(
        test,
        InitializeEventInstruction {
            admin: ADMIN,
            token_mint: TOKEN_MINT,
            event_id: EVENT_ID,
            betting_closes_at: BETTING_CLOSES_AT,
            description: "Top-grossing film".to_string(),
        },
    )
    .succeeds();
    for (index, label) in labels.iter().enumerate() {
        send(
            test,
            AddOutcomeInstruction {
                admin: ADMIN,
                event_event_id_seed: EVENT_ID,
                event_outcome_count_seed: index as u8,
                label: label.to_string(),
            },
        )
        .succeeds();
    }
}

/// Give `bettor` a funded token account at `token_account`.
fn add_bettor(test: &mut Test, bettor: Address, token_account: Address) {
    add_wallet(test, bettor);
    add_token_account(test, token_account, TOKEN_MINT, bettor, STARTING_TOKENS);
}

fn bet(bettor: Address, token_account: Address, outcome: u8, amount: u64) -> PlaceBetInstruction {
    bet_on(bettor, token_account, outcome, amount)
}

/// The same as `bet`, for tests whose local `bet` is an address.
fn bet_on(
    bettor: Address,
    token_account: Address,
    outcome: u8,
    amount: u64,
) -> PlaceBetInstruction {
    PlaceBetInstruction {
        bettor,
        token_mint: TOKEN_MINT,
        event_event_id_seed: EVENT_ID,
        outcome_index_seed: outcome,
        bettor_token_account: token_account,
        amount,
    }
}

fn close_outcome(admin: Address, outcome_index: u8) -> CloseOutcomeInstruction {
    CloseOutcomeInstruction {
        admin,
        event_event_id_seed: EVENT_ID,
        outcome_index_seed: outcome_index,
    }
}

fn close_event(admin: Address) -> CloseEventInstruction {
    CloseEventInstruction {
        admin,
        token_mint: TOKEN_MINT,
        event_event_id_seed: EVENT_ID,
        fee_recipient_token_account: FEE_RECIPIENT_TOKEN,
    }
}

/// Closes a finished event's Outcome accounts and then the event itself, as
/// the admin, asserting that each rent comes back to the admin and that every
/// closed account is gone. quasar-test charges no transaction fee, so the
/// admin's balance rises by exactly each account's rent. Returns what the
/// vault held before it closed.
fn close_outcomes_and_event(test: &mut Test, outcome_count: u8) -> u64 {
    let event = event_address();
    let vault = vault_address(&event);

    for index in 0..outcome_count {
        let outcome = outcome_address(&event, index);
        let outcome_rent = test.lamports(&outcome);
        let admin_before = test.lamports(&ADMIN);
        send(test, close_outcome(ADMIN, index)).succeeds();
        assert_closed(test, outcome);
        assert_eq!(test.lamports(&ADMIN), admin_before + outcome_rent);
    }
    assert_eq!(test.read::<Event>(&event).open_outcomes, 0);

    let vault_balance = tokens(test, vault);
    let event_rent = test.lamports(&event);
    let vault_rent = test.lamports(&vault);
    let admin_before = test.lamports(&ADMIN);
    send(test, close_event(ADMIN)).succeeds();
    assert_closed(test, event);
    assert_closed(test, vault);
    assert_eq!(
        test.lamports(&ADMIN),
        admin_before + event_rent + vault_rent
    );
    vault_balance
}

fn settle(winning_outcome_index: u8) -> SettleEventInstruction {
    SettleEventInstruction {
        admin: ADMIN,
        token_mint: TOKEN_MINT,
        event_event_id_seed: EVENT_ID,
        fee_recipient_token_account: FEE_RECIPIENT_TOKEN,
        winning_outcome_index,
    }
}

fn open_betting(admin: Address) -> OpenBettingInstruction {
    OpenBettingInstruction {
        admin,
        event_event_id_seed: EVENT_ID,
    }
}

/// The outcome list is final once betting opens, and nobody can bet before it
/// is. A bet on a draft would otherwise let anyone freeze a half-built market,
/// and an outcome added after a bet would change the question under it.
#[test]
fn outcomes_lock_when_betting_opens() {
    let test = &mut Test::new(ID, "quasar_betting_market");
    base_world(test);
    add_bettor(test, BETTOR_A, TOKEN_A);
    draft_event(test, &["Glowbugs 3"]);

    send(test, bet(BETTOR_A, TOKEN_A, 0, 100)).fails(BettingError::EventNotOpen);

    send(
        test,
        AddOutcomeInstruction {
            admin: ADMIN,
            event_event_id_seed: EVENT_ID,
            event_outcome_count_seed: 1,
            label: "The Quiet Floor".to_string(),
        },
    )
    .succeeds();
    send(test, open_betting(ADMIN)).succeeds();

    send(
        test,
        AddOutcomeInstruction {
            admin: ADMIN,
            event_event_id_seed: EVENT_ID,
            event_outcome_count_seed: 2,
            label: "Late entry".to_string(),
        },
    )
    .fails(BettingError::EventNotDraft);
    send(test, open_betting(ADMIN)).fails(BettingError::EventNotDraft);
}

/// A market needs a losing side, and only the admin can open it.
#[test]
fn open_betting_needs_two_outcomes_and_the_admin() {
    let test = &mut Test::new(ID, "quasar_betting_market");
    base_world(test);
    add_wallet(test, ATTACKER);
    draft_event(test, &["The only horse"]);

    send(test, open_betting(ADMIN)).fails(BettingError::NotEnoughOutcomes);

    send(
        test,
        AddOutcomeInstruction {
            admin: ADMIN,
            event_event_id_seed: EVENT_ID,
            event_outcome_count_seed: 1,
            label: "A second horse".to_string(),
        },
    )
    .succeeds();
    send(test, open_betting(ATTACKER)).fails(BettingError::Unauthorized);
    send(test, open_betting(ADMIN)).succeeds();
    assert_eq!(
        test.read::<Event>(&event_address()).status,
        EventStatus::Open as u8
    );
}

/// Ending a market is the admin's alone: a stranger can neither settle it to
/// an outcome nor cancel it, and the event stays open for the admin to settle.
#[test]
fn settle_and_cancel_reject_a_non_admin_signer() {
    let test = &mut Test::new(ID, "quasar_betting_market");
    base_world(test);
    add_wallet(test, ATTACKER);
    add_bettor(test, BETTOR_A, TOKEN_A);
    add_bettor(test, BETTOR_C, TOKEN_C);
    draft_event(test, &["Yes", "No"]);
    send(test, open_betting(ADMIN)).succeeds();
    let event = event_address();

    send(test, bet(BETTOR_A, TOKEN_A, 0, 100)).succeeds();
    send(test, bet(BETTOR_C, TOKEN_C, 1, 200)).succeeds();

    send(
        test,
        CancelEventInstruction {
            admin: ATTACKER,
            event_event_id_seed: EVENT_ID,
        },
    )
    .fails(BettingError::Unauthorized);

    // Betting has closed, so the only thing stopping the attacker is the
    // signer.
    warp_to_timestamp(test, BETTING_CLOSES_AT);
    send(
        test,
        SettleEventInstruction {
            admin: ATTACKER,
            token_mint: TOKEN_MINT,
            event_event_id_seed: EVENT_ID,
            fee_recipient_token_account: FEE_RECIPIENT_TOKEN,
            winning_outcome_index: 0,
        },
    )
    .fails(BettingError::Unauthorized);
    assert_eq!(test.read::<Event>(&event).status, EventStatus::Open as u8);
    assert_eq!(tokens(test, FEE_RECIPIENT_TOKEN), 0);

    // The admin settles the same event, so the refusals were the signer's.
    send(test, settle(0)).succeeds();
    assert_eq!(
        test.read::<Event>(&event).status,
        EventStatus::Settled as u8
    );
}

/// Bets land strictly before the close time and settlement only at or after
/// it, so there is no second at which someone who knows the result can still
/// stake, and none at which the admin can end the market early.
#[test]
fn betting_closes_at_the_close_time() {
    let test = &mut Test::new(ID, "quasar_betting_market");
    base_world(test);
    add_bettor(test, BETTOR_A, TOKEN_A);
    add_bettor(test, BETTOR_B, TOKEN_B);
    draft_event(test, &["Home", "Away"]);
    send(test, open_betting(ADMIN)).succeeds();

    warp_to_timestamp(test, BETTING_CLOSES_AT - 1);
    send(test, bet(BETTOR_A, TOKEN_A, 0, 100)).succeeds();
    send(test, settle(0)).fails(BettingError::BettingStillOpen);

    warp_to_timestamp(test, BETTING_CLOSES_AT);
    send(test, bet(BETTOR_B, TOKEN_B, 1, 100)).fails(BettingError::BettingClosed);
    send(test, settle(0)).succeeds();
}

#[test]
fn initialize_event_rejects_a_close_time_in_the_past() {
    let test = &mut Test::new(ID, "quasar_betting_market");
    base_world(test);

    send(
        test,
        InitializeEventInstruction {
            admin: ADMIN,
            token_mint: TOKEN_MINT,
            event_id: EVENT_ID,
            betting_closes_at: START_TIME,
            description: "Already over".to_string(),
        },
    )
    .fails(BettingError::CloseTimeInPast);
}

/// A wallet can hold as many open positions as it likes: forty bets across
/// forty outcomes all land. The program keeps no per-wallet index of open bets,
/// so there is no list to fill.
#[test]
fn no_cap_on_open_bets_per_wallet() {
    let test = &mut Test::new(ID, "quasar_betting_market");
    const OUTCOME_COUNT: u8 = 40;
    const STAKE: u64 = 10;
    base_world(test);
    add_bettor(test, BETTOR_A, TOKEN_A);
    let labels: Vec<String> = (0..OUTCOME_COUNT)
        .map(|index| format!("Runner {index}"))
        .collect();
    let label_refs: Vec<&str> = labels.iter().map(String::as_str).collect();
    draft_event(test, &label_refs);
    send(test, open_betting(ADMIN)).succeeds();

    let event = event_address();
    for index in 0..OUTCOME_COUNT {
        send(test, bet(BETTOR_A, TOKEN_A, index, STAKE)).succeeds();
        let outcome = outcome_address(&event, index);
        let bet_state = test.read::<Bet>(&bet_address(&outcome, &BETTOR_A));
        assert_eq!(bet_state.bettor, BETTOR_A, "bet {index} records its bettor");
    }
    assert_eq!(
        tokens(test, TOKEN_A),
        STARTING_TOKENS - OUTCOME_COUNT as u64 * STAKE
    );
}

/// The whole lifecycle through to every account closing. Stakes are chosen so
/// the pro-rata split does not divide evenly: outcome 0 pool 300 (A 100 in two
/// bets, B 200), outcome 1 pool 250 (C). Outcome 0 wins: losing pool 250, fee
/// ceil(2.5) = 3 (1%, rounded up), distributable 247; A gets
/// floor(100 * 247 / 300) = 82 and B floor(200 * 247 / 300) = 164, so one minor
/// unit of dust stays in the vault until `close_event` pays it to the fee
/// recipient.
#[test]
fn close_event_pays_dust_to_fee_recipient_and_returns_rent() {
    let test = &mut Test::new(ID, "quasar_betting_market");
    base_world(test);
    add_bettor(test, BETTOR_A, TOKEN_A);
    add_bettor(test, BETTOR_B, TOKEN_B);
    add_bettor(test, BETTOR_C, TOKEN_C);
    draft_event(test, &["Yes", "No"]);
    send(test, open_betting(ADMIN)).succeeds();

    let event = event_address();
    let vault = vault_address(&event);
    let outcome0 = outcome_address(&event, 0);
    let outcome1 = outcome_address(&event, 1);
    let bet_a = bet_address(&outcome0, &BETTOR_A);
    let bet_b = bet_address(&outcome0, &BETTOR_B);
    let bet_c = bet_address(&outcome1, &BETTOR_C);

    // A's second bet tops up the existing Bet account rather than creating
    // another, so it counts once among the open bets.
    send(test, bet(BETTOR_A, TOKEN_A, 0, 60)).succeeds();
    send(test, bet(BETTOR_A, TOKEN_A, 0, 40)).succeeds();
    send(test, bet(BETTOR_B, TOKEN_B, 0, 200)).succeeds();
    send(test, bet(BETTOR_C, TOKEN_C, 1, 250)).succeeds();
    let event_state = test.read::<Event>(&event);
    assert_eq!(event_state.open_bets, 3);
    assert_eq!(event_state.open_outcomes, 2);
    assert_eq!(event_state.total_pool, 550);

    warp_to_timestamp(test, BETTING_CLOSES_AT);
    send(test, settle(0)).succeeds();
    // 1% of 250 is 2.5; the fee rounds up.
    assert_eq!(tokens(test, FEE_RECIPIENT_TOKEN), 3);
    assert_eq!(test.read::<Event>(&event).distributable_losing_pool, 247);

    // C closes the losing bet; A and B claim.
    send(
        test,
        CloseLosingBetInstruction {
            bettor: BETTOR_C,
            event_event_id_seed: EVENT_ID,
            bet: bet_c,
        },
    )
    .succeeds();
    assert_closed(test, bet_c);
    assert_eq!(test.read::<Event>(&event).open_bets, 2);
    for (winner, winner_token, winner_bet) in
        [(BETTOR_A, TOKEN_A, bet_a), (BETTOR_B, TOKEN_B, bet_b)]
    {
        send(
            test,
            ClaimWinningsInstruction {
                bettor: winner,
                token_mint: TOKEN_MINT,
                event_event_id_seed: EVENT_ID,
                bet: winner_bet,
                bettor_token_account: winner_token,
            },
        )
        .succeeds();
        assert_closed(test, winner_bet);
    }
    assert_eq!(tokens(test, TOKEN_A), STARTING_TOKENS - 100 + 182);
    assert_eq!(tokens(test, TOKEN_B), STARTING_TOKENS - 200 + 364);
    assert_eq!(test.read::<Event>(&event).open_bets, 0);

    // The two floors left one minor unit in the vault.
    assert_eq!(tokens(test, vault), 1);

    // Outcome accounts close before the event does.
    send(test, close_event(ADMIN)).fails(BettingError::OutcomesStillOpen);

    let vault_balance_at_close = close_outcomes_and_event(test, 2);
    assert_eq!(vault_balance_at_close, 1);
    // The dust joined the fee: 3 + 1.
    assert_eq!(tokens(test, FEE_RECIPIENT_TOKEN), 4);
}

/// A settled event keeps its Event and Outcome accounts while any Bet account
/// of it is open. The claim and the losing-bet close read only the event and
/// the bet, so the outcome half is an ordering rule: an Outcome stays open
/// for as long as any Bet of the event names it by address.
#[test]
fn close_event_refused_while_a_bet_is_open() {
    let test = &mut Test::new(ID, "quasar_betting_market");
    base_world(test);
    add_bettor(test, BETTOR_A, TOKEN_A);
    add_bettor(test, BETTOR_C, TOKEN_C);
    draft_event(test, &["Yes", "No"]);
    send(test, open_betting(ADMIN)).succeeds();

    let event = event_address();
    let outcome0 = outcome_address(&event, 0);
    let outcome1 = outcome_address(&event, 1);
    let bet_a = bet_address(&outcome0, &BETTOR_A);
    let bet_c = bet_address(&outcome1, &BETTOR_C);

    send(test, bet(BETTOR_A, TOKEN_A, 0, 100)).succeeds();
    send(test, bet(BETTOR_C, TOKEN_C, 1, 300)).succeeds();
    warp_to_timestamp(test, BETTING_CLOSES_AT);
    send(test, settle(0)).succeeds();

    // A has claimed; C's losing bet is still open.
    send(
        test,
        ClaimWinningsInstruction {
            bettor: BETTOR_A,
            token_mint: TOKEN_MINT,
            event_event_id_seed: EVENT_ID,
            bet: bet_a,
            bettor_token_account: TOKEN_A,
        },
    )
    .succeeds();
    assert_closed(test, bet_a);
    assert_eq!(test.read::<Event>(&event).open_bets, 1);

    send(test, close_event(ADMIN)).fails(BettingError::BetsStillOpen);
    send(test, close_outcome(ADMIN, 1)).fails(BettingError::BetsStillOpen);

    // Once C closes the bet, everything else can close.
    send(
        test,
        CloseLosingBetInstruction {
            bettor: BETTOR_C,
            event_event_id_seed: EVENT_ID,
            bet: bet_c,
        },
    )
    .succeeds();
    assert_closed(test, bet_c);
    close_outcomes_and_event(test, 2);
}

/// A draft or open event has not finished, so its accounts cannot close,
/// even when nobody has bet. Cancelling it is what lets it close.
#[test]
fn close_event_refused_while_event_is_open() {
    let test = &mut Test::new(ID, "quasar_betting_market");
    base_world(test);
    draft_event(test, &["Yes", "No"]);

    // As a draft...
    send(test, close_event(ADMIN)).fails(BettingError::EventNotFinished);
    send(test, close_outcome(ADMIN, 0)).fails(BettingError::EventNotFinished);

    // ...and once open.
    send(test, open_betting(ADMIN)).succeeds();
    send(test, close_event(ADMIN)).fails(BettingError::EventNotFinished);

    // Cancelled with no bets, it closes straight away.
    send(
        test,
        CancelEventInstruction {
            admin: ADMIN,
            event_event_id_seed: EVENT_ID,
        },
    )
    .succeeds();
    let vault_balance_at_close = close_outcomes_and_event(test, 2);
    assert_eq!(vault_balance_at_close, 0);
}

#[test]
fn only_admin_can_close_outcomes_and_event() {
    let test = &mut Test::new(ID, "quasar_betting_market");
    base_world(test);
    add_wallet(test, ATTACKER);
    add_bettor(test, BETTOR_A, TOKEN_A);
    add_bettor(test, BETTOR_C, TOKEN_C);
    draft_event(test, &["Yes", "No"]);
    send(test, open_betting(ADMIN)).succeeds();

    let event = event_address();
    let outcome0 = outcome_address(&event, 0);
    let outcome1 = outcome_address(&event, 1);
    let bet_a = bet_address(&outcome0, &BETTOR_A);
    let bet_c = bet_address(&outcome1, &BETTOR_C);

    send(test, bet(BETTOR_A, TOKEN_A, 0, 100)).succeeds();
    send(test, bet(BETTOR_C, TOKEN_C, 1, 300)).succeeds();
    warp_to_timestamp(test, BETTING_CLOSES_AT);
    send(test, settle(0)).succeeds();
    send(
        test,
        ClaimWinningsInstruction {
            bettor: BETTOR_A,
            token_mint: TOKEN_MINT,
            event_event_id_seed: EVENT_ID,
            bet: bet_a,
            bettor_token_account: TOKEN_A,
        },
    )
    .succeeds();
    send(
        test,
        CloseLosingBetInstruction {
            bettor: BETTOR_C,
            event_event_id_seed: EVENT_ID,
            bet: bet_c,
        },
    )
    .succeeds();

    // Every bet is closed, so only the signer stands between the attacker and
    // the rent.
    send(test, close_outcome(ATTACKER, 0)).fails(BettingError::Unauthorized);
    send(test, close_event(ATTACKER)).fails(BettingError::Unauthorized);
    assert!(test.lamports(&event) > 0, "the event stays open");
    assert!(test.lamports(&outcome0) > 0, "the outcome stays open");

    close_outcomes_and_event(test, 2);
}
