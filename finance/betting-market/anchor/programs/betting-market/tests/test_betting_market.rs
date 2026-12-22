use {
    anchor_lang::{
        solana_program::{instruction::Instruction, system_instruction},
        system_program, AccountDeserialize, Address, InstructionData, ToAccountMetas,
    },
    anchor_v2_testing::{litesvm::LiteSVM, Keypair, Signer},
    // `Event` through `state`: the prelude's `Event` trait shadows the glob
    // re-export at the crate root.
    betting_market::{
        error::BettingError,
        state::{Event, EventStatus},
        Bet,
    },
    // LiteSVM's get_sysvar / set_sysvar want the host-side Clock.
    solana_clock::Clock,
    solana_kite::{
        create_associated_token_account, create_token_mint, create_wallet, get_sol_balance,
        get_token_account_balance, mint_tokens_to_token_account,
        send_transaction_from_instructions, SolanaKiteError,
    },
};

const DECIMALS: u8 = 6;
// How a claim in a token other than the config's fails: Anchor's
// `ConstraintAddress`, from `address = config.token_mint`.
const WRONG_TOKEN_ERROR: &str = "Custom(2012)";
const FEE_BPS: u16 = 200; // 2%

// A fixed unix timestamp the clock is warped to before anything is written,
// so every market's betting window is deterministic: it closes a week later.
const START_TIME: i64 = 1_750_000_000;
const SECONDS_PER_DAY: i64 = 24 * 60 * 60;
const BETTING_CLOSES_AT: i64 = START_TIME + 7 * SECONDS_PER_DAY;

fn token_program_id() -> Address {
    "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA"
        .parse()
        .unwrap()
}

fn ata_program_id() -> Address {
    "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL"
        .parse()
        .unwrap()
}

fn derive_ata(wallet: &Address, mint: &Address) -> Address {
    Address::find_program_address(
        &[wallet.as_ref(), token_program_id().as_ref(), mint.as_ref()],
        &ata_program_id(),
    )
    .0
}

fn config_pda() -> Address {
    Address::find_program_address(&[b"config"], &betting_market::id()).0
}

fn event_pda(event_id: u64) -> Address {
    Address::find_program_address(&[b"event", &event_id.to_le_bytes()], &betting_market::id()).0
}

fn outcome_pda(event: &Address, index: u8) -> Address {
    Address::find_program_address(
        &[b"outcome", event.as_ref(), &[index]],
        &betting_market::id(),
    )
    .0
}

fn bet_pda(outcome: &Address, bettor: &Address) -> Address {
    Address::find_program_address(
        &[b"bet", outcome.as_ref(), bettor.as_ref()],
        &betting_market::id(),
    )
    .0
}

struct Market {
    svm: LiteSVM,
    admin: Keypair,
    mint: Address,
    fee_recipient: Keypair,
    fee_recipient_ata: Address,
}

// Spin up the SVM with the program loaded, an admin wallet, the stake-token mint
// (admin is the mint authority), and a fee-recipient wallet with an ATA.
fn setup() -> Market {
    let mut svm = anchor_v2_testing::svm();
    let program_bytes = include_bytes!("../../../target/deploy/betting_market.so");
    svm.add_program(betting_market::id(), program_bytes)
        .unwrap();

    warp_to(&mut svm, START_TIME);

    // `admin` deployed the program, so it is the upgrade authority and the
    // only wallet that can create the config.
    let admin = create_wallet(&mut svm, 100_000_000_000).unwrap();
    set_upgrade_authority(&mut svm, &admin.pubkey());
    let mint = create_token_mint(&mut svm, &admin, DECIMALS, None, None).unwrap();

    let fee_recipient = create_wallet(&mut svm, 10_000_000_000).unwrap();
    let fee_recipient_ata =
        create_associated_token_account(&mut svm, &fee_recipient.pubkey(), &mint, &admin, None)
            .unwrap();

    Market {
        svm,
        admin,
        mint,
        fee_recipient,
        fee_recipient_ata,
    }
}

/// The `ProgramData` account the loader keeps for the program.
fn program_data_address() -> Address {
    let loader: Address = "BPFLoaderUpgradeab1e11111111111111111111111"
        .parse()
        .unwrap();
    Address::find_program_address(&[betting_market::id().as_ref()], &loader).0
}

/// LiteSVM deploys programs with no upgrade authority. This writes
/// `upgrade_authority` into the program's `ProgramData` account, as a real
/// deploy by that wallet would. The layout is a 4-byte tag, an 8-byte slot, a
/// 1-byte "has authority" flag, then the authority's address.
fn set_upgrade_authority(svm: &mut LiteSVM, upgrade_authority: &Address) {
    let program_data = program_data_address();
    let mut account = svm
        .get_account(&program_data)
        .expect("LiteSVM creates the ProgramData account");
    account.data[12] = 1;
    account.data[13..45].copy_from_slice(upgrade_authority.as_ref());
    svm.set_account(program_data, account).unwrap();
}

// Move the clock to `unix_timestamp`. Also expires the blockhash, so a retried
// instruction after the warp is not dropped as a duplicate.
fn warp_to(svm: &mut LiteSVM, unix_timestamp: i64) {
    let mut clock: Clock = svm.get_sysvar();
    clock.unix_timestamp = unix_timestamp;
    svm.set_sysvar(&clock);
    svm.expire_blockhash();
}

// Anchor numbers a program's errors from 6000 in declaration order, and a
// failed transaction reports the number as `Custom(n)`. Matching it proves the
// transaction failed for the rule under test, not for some unrelated reason.
fn assert_fails_with(result: Result<(), SolanaKiteError>, expected: BettingError) {
    let code = 6000 + expected as u32;
    assert_fails_with_text(result, &format!("Custom({code})"));
}

// Anchor 2 reports a failed account check as a plain `ProgramError` rather
// than a numbered code, so it is matched by its Debug text.
fn assert_fails_with_text(result: Result<(), SolanaKiteError>, expected: &str) {
    let error = format!("{:?}", result.expect_err("transaction should have failed"));
    assert!(
        error.contains(expected),
        "expected error {expected}, got: {error}"
    );
}

// Create a funded bettor with a token ATA holding `amount` of the stake token.
fn create_bettor(market: &mut Market, amount: u64) -> (Keypair, Address) {
    let bettor = create_wallet(&mut market.svm, 10_000_000_000).unwrap();
    let ata = create_associated_token_account(
        &mut market.svm,
        &bettor.pubkey(),
        &market.mint,
        &market.admin,
        None,
    )
    .unwrap();
    mint_tokens_to_token_account(
        &mut market.svm,
        &market.mint,
        &ata,
        amount,
        &market.admin,
        None,
    )
    .unwrap();
    (bettor, ata)
}

fn initialize_config_ix(admin: Address, mint: Address, fee_recipient: Address) -> Instruction {
    Instruction::new_with_bytes(
        betting_market::id(),
        &betting_market::instruction::InitializeConfig {
            default_fee_bps: FEE_BPS,
            fee_recipient,
        }
        .data(),
        betting_market::accounts::InitializeConfigAccountConstraints {
            admin,
            token_mint: mint,
            config: config_pda(),
            program_data: program_data_address(),
            token_program: token_program_id(),
            system_program: system_program::ID,
        }
        .to_account_metas(None),
    )
}

fn initialize_event_ix(
    admin: Address,
    mint: Address,
    event_id: u64,
    description: &str,
) -> Instruction {
    initialize_event_closing_at_ix(admin, mint, event_id, description, BETTING_CLOSES_AT)
}

fn initialize_event_closing_at_ix(
    admin: Address,
    mint: Address,
    event_id: u64,
    description: &str,
    betting_closes_at: i64,
) -> Instruction {
    let event = event_pda(event_id);
    Instruction::new_with_bytes(
        betting_market::id(),
        &betting_market::instruction::InitializeEvent {
            event_id,
            betting_closes_at,
            description: description.to_string(),
        }
        .data(),
        betting_market::accounts::InitializeEventAccountConstraints {
            admin,
            config: config_pda(),
            token_mint: mint,
            event,
            vault: derive_ata(&event, &mint),
            associated_token_program: ata_program_id(),
            token_program: token_program_id(),
            system_program: system_program::ID,
        }
        .to_account_metas(None),
    )
}

fn add_outcome_ix(admin: Address, event_id: u64, index: u8, label: &str) -> Instruction {
    let event = event_pda(event_id);
    Instruction::new_with_bytes(
        betting_market::id(),
        &betting_market::instruction::AddOutcome {
            label: label.to_string(),
        }
        .data(),
        betting_market::accounts::AddOutcomeAccountConstraints {
            admin,
            config: config_pda(),
            event,
            outcome: outcome_pda(&event, index),
            system_program: system_program::ID,
        }
        .to_account_metas(None),
    )
}

fn open_betting_ix(admin: Address, event_id: u64) -> Instruction {
    Instruction::new_with_bytes(
        betting_market::id(),
        &betting_market::instruction::OpenBetting {}.data(),
        betting_market::accounts::OpenBettingAccountConstraints {
            admin,
            config: config_pda(),
            event: event_pda(event_id),
        }
        .to_account_metas(None),
    )
}

fn place_bet_ix(
    mint: Address,
    bettor: &Address,
    bettor_ata: &Address,
    event_id: u64,
    outcome_index: u8,
    amount: u64,
) -> Instruction {
    let event = event_pda(event_id);
    let outcome = outcome_pda(&event, outcome_index);
    Instruction::new_with_bytes(
        betting_market::id(),
        &betting_market::instruction::PlaceBet { amount }.data(),
        betting_market::accounts::PlaceBetAccountConstraints {
            bettor: *bettor,
            config: config_pda(),
            token_mint: mint,
            event,
            outcome,
            bettor_token_account: *bettor_ata,
            vault: derive_ata(&event, &mint),
            bet: bet_pda(&outcome, bettor),
            associated_token_program: ata_program_id(),
            token_program: token_program_id(),
            system_program: system_program::ID,
        }
        .to_account_metas(None),
    )
}

fn settle_event_ix(
    admin: Address,
    mint: Address,
    fee_recipient: Address,
    fee_recipient_ata: Address,
    event_id: u64,
    winning_outcome_index: u8,
) -> Instruction {
    let event = event_pda(event_id);
    Instruction::new_with_bytes(
        betting_market::id(),
        &betting_market::instruction::SettleEvent {
            winning_outcome_index,
        }
        .data(),
        betting_market::accounts::SettleEventAccountConstraints {
            admin,
            config: config_pda(),
            token_mint: mint,
            event,
            winning_outcome: outcome_pda(&event, winning_outcome_index),
            vault: derive_ata(&event, &mint),
            fee_recipient,
            fee_recipient_token_account: fee_recipient_ata,
            associated_token_program: ata_program_id(),
            token_program: token_program_id(),
            system_program: system_program::ID,
        }
        .to_account_metas(None),
    )
}

fn claim_winnings_ix(
    mint: Address,
    bettor: &Address,
    bettor_ata: &Address,
    event_id: u64,
    outcome_index: u8,
) -> Instruction {
    let event = event_pda(event_id);
    let outcome = outcome_pda(&event, outcome_index);
    Instruction::new_with_bytes(
        betting_market::id(),
        &betting_market::instruction::ClaimWinnings {}.data(),
        betting_market::accounts::ClaimWinningsAccountConstraints {
            bettor: *bettor,
            config: config_pda(),
            token_mint: mint,
            event,
            bet: bet_pda(&outcome, bettor),
            bettor_token_account: *bettor_ata,
            vault: derive_ata(&event, &mint),
            token_program: token_program_id(),
        }
        .to_account_metas(None),
    )
}

fn cancel_event_ix(admin: Address, event_id: u64) -> Instruction {
    Instruction::new_with_bytes(
        betting_market::id(),
        &betting_market::instruction::CancelEvent {}.data(),
        betting_market::accounts::CancelEventAccountConstraints {
            admin,
            config: config_pda(),
            event: event_pda(event_id),
        }
        .to_account_metas(None),
    )
}

fn claim_refund_ix(
    mint: Address,
    bettor: &Address,
    bettor_ata: &Address,
    event_id: u64,
    outcome_index: u8,
) -> Instruction {
    let event = event_pda(event_id);
    let outcome = outcome_pda(&event, outcome_index);
    Instruction::new_with_bytes(
        betting_market::id(),
        &betting_market::instruction::ClaimRefund {}.data(),
        betting_market::accounts::ClaimRefundAccountConstraints {
            bettor: *bettor,
            config: config_pda(),
            token_mint: mint,
            event,
            bet: bet_pda(&outcome, bettor),
            bettor_token_account: *bettor_ata,
            vault: derive_ata(&event, &mint),
            token_program: token_program_id(),
        }
        .to_account_metas(None),
    )
}

fn close_losing_bet_ix(bettor: &Address, event_id: u64, outcome_index: u8) -> Instruction {
    let event = event_pda(event_id);
    let outcome = outcome_pda(&event, outcome_index);
    Instruction::new_with_bytes(
        betting_market::id(),
        &betting_market::instruction::CloseLosingBet {}.data(),
        betting_market::accounts::CloseLosingBetAccountConstraints {
            bettor: *bettor,
            event,
            bet: bet_pda(&outcome, bettor),
        }
        .to_account_metas(None),
    )
}

fn close_outcome_ix(admin: Address, event_id: u64, outcome_index: u8) -> Instruction {
    let event = event_pda(event_id);
    Instruction::new_with_bytes(
        betting_market::id(),
        &betting_market::instruction::CloseOutcome {}.data(),
        betting_market::accounts::CloseOutcomeAccountConstraints {
            admin,
            config: config_pda(),
            event,
            outcome: outcome_pda(&event, outcome_index),
        }
        .to_account_metas(None),
    )
}

fn close_event_ix(
    admin: Address,
    mint: Address,
    fee_recipient: Address,
    fee_recipient_ata: Address,
    event_id: u64,
) -> Instruction {
    let event = event_pda(event_id);
    Instruction::new_with_bytes(
        betting_market::id(),
        &betting_market::instruction::CloseEvent {}.data(),
        betting_market::accounts::CloseEventAccountConstraints {
            admin,
            config: config_pda(),
            token_mint: mint,
            event,
            vault: derive_ata(&event, &mint),
            fee_recipient,
            fee_recipient_token_account: fee_recipient_ata,
            associated_token_program: ata_program_id(),
            token_program: token_program_id(),
            system_program: system_program::ID,
        }
        .to_account_metas(None),
    )
}

// A closed account has no lamports and no data. A Bet account lives only
// while its position is open: claiming, refunding or closing it as a loser
// closes the account. Outcome accounts, the vault and the Event account close
// through `close_outcome` and `close_event` once the event is finished.
fn account_is_open(market: &Market, address: &Address) -> bool {
    market
        .svm
        .get_account(address)
        .is_some_and(|account| account.lamports > 0 && !account.data.is_empty())
}

// The lamports an open account holds, which closing it returns to whoever
// paid its rent.
fn rent_of(market: &Market, address: &Address) -> u64 {
    market.svm.get_account(address).unwrap().lamports
}

// What one transaction with a single signer costs its fee payer, measured by
// sending the admin a zero-lamport transfer to themselves: nothing else in
// that transaction moves lamports. A fresh blockhash first, so repeated
// measurements are distinct transactions.
fn transaction_fee(market: &mut Market) -> u64 {
    let admin = market.admin.pubkey();
    market.svm.expire_blockhash();
    let before = get_sol_balance(&market.svm, &admin);
    send_transaction_from_instructions(
        &mut market.svm,
        vec![system_instruction::transfer(&admin, &admin, 0)],
        &[&market.admin],
        &admin,
        None,
    )
    .unwrap();
    before - get_sol_balance(&market.svm, &admin)
}

fn read_event(market: &Market, event_id: u64) -> Event {
    let account = market.svm.get_account(&event_pda(event_id)).unwrap();
    Event::try_deserialize(&mut account.data.as_slice()).unwrap()
}

// Closes a finished event's Outcome accounts and then the event itself, as
// the admin, asserting that each rent comes back to the admin and that every
// closed account is gone. Returns what the vault held before it closed.
fn close_outcomes_and_event(market: &mut Market, event_id: u64, outcome_count: u8) -> u64 {
    let admin = market.admin.pubkey();
    let mint = market.mint;
    let fee_recipient = market.fee_recipient.pubkey();
    let fee_recipient_ata = market.fee_recipient_ata;
    let event = event_pda(event_id);
    let vault = derive_ata(&event, &mint);
    let fee = transaction_fee(market);

    for index in 0..outcome_count {
        let outcome = outcome_pda(&event, index);
        let outcome_rent = rent_of(market, &outcome);
        let admin_before = get_sol_balance(&market.svm, &admin);
        send_transaction_from_instructions(
            &mut market.svm,
            vec![close_outcome_ix(admin, event_id, index)],
            &[&market.admin],
            &admin,
            None,
        )
        .unwrap();
        assert!(
            !account_is_open(market, &outcome),
            "outcome {index} must be closed"
        );
        assert_eq!(
            get_sol_balance(&market.svm, &admin),
            admin_before + outcome_rent - fee,
            "outcome {index}'s rent must return to the admin"
        );
    }
    assert_eq!(read_event(market, event_id).open_outcomes, 0);

    let vault_balance = get_token_account_balance(&market.svm, &vault).unwrap();
    let event_rent = rent_of(market, &event);
    let vault_rent = rent_of(market, &vault);
    let admin_before = get_sol_balance(&market.svm, &admin);
    send_transaction_from_instructions(
        &mut market.svm,
        vec![close_event_ix(
            admin,
            mint,
            fee_recipient,
            fee_recipient_ata,
            event_id,
        )],
        &[&market.admin],
        &admin,
        None,
    )
    .unwrap();
    assert!(!account_is_open(market, &event));
    assert!(!account_is_open(market, &vault));
    assert_eq!(
        get_sol_balance(&market.svm, &admin),
        admin_before + event_rent + vault_rent - fee,
        "the event's and the vault's rent must return to the admin"
    );
    vault_balance
}

// A bettor's open positions are the Bet accounts whose `bettor` field is their
// address. An RPC client finds them with getProgramAccounts and a memcmp filter
// at this offset, so the program keeps no per-wallet index (and no cap on
// how many positions a wallet holds).
const BET_BETTOR_OFFSET: usize = 8;

fn read_bet(market: &Market, bet: &Address) -> Bet {
    let account = market.svm.get_account(bet).unwrap();
    Bet::try_deserialize(&mut account.data.as_slice()).unwrap()
}

fn init_config(market: &mut Market) {
    let admin = market.admin.pubkey();
    let mint = market.mint;
    let fee_recipient = market.fee_recipient.pubkey();
    send_transaction_from_instructions(
        &mut market.svm,
        vec![initialize_config_ix(admin, mint, fee_recipient)],
        &[&market.admin],
        &admin,
        None,
    )
    .unwrap();
}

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

/// Tries to create the config with a Token Extensions token as the stake
/// token. The token charges `transfer_fee_basis_points` on every transfer
/// when that is set. Returns the market and the result of the transaction.
fn initialize_config_with_token_extensions_token(
    transfer_fee_basis_points: Option<u16>,
) -> (Market, Result<(), SolanaKiteError>) {
    let mut market = setup();
    let admin = market.admin.pubkey();
    let fee_recipient = market.fee_recipient.pubkey();
    market.mint = add_token_extensions_mint(
        &mut market.svm,
        &admin,
        &admin,
        DECIMALS,
        transfer_fee_basis_points,
    );

    let mut instruction = initialize_config_ix(admin, market.mint, fee_recipient);
    for account in instruction.accounts.iter_mut() {
        if account.pubkey == token_program_id() {
            account.pubkey = token_extensions_program_id();
        }
    }
    let result = send_transaction_from_instructions(
        &mut market.svm,
        vec![instruction],
        &[&market.admin],
        &admin,
        None,
    );
    (market, result)
}

/// Maria (`market.admin`) deployed the program, so she is its upgrade
/// authority. Before she has created the config, Mallory calls
/// `initialize_config` with herself as the signer and as the fee recipient.
/// The config can only be created once and its admin alone settles every
/// event, so if the first caller could create it Mallory would choose the
/// winning outcome of every event for good. Only the upgrade authority may
/// create it.
#[test]
fn test_only_the_upgrade_authority_can_create_the_config() {
    let mut market = setup();
    let mallory = create_wallet(&mut market.svm, 10_000_000_000).unwrap();

    let result = send_transaction_from_instructions(
        &mut market.svm,
        vec![initialize_config_ix(
            mallory.pubkey(),
            market.mint,
            mallory.pubkey(),
        )],
        &[&mallory],
        &mallory.pubkey(),
        None,
    );
    assert_fails_with(result, BettingError::NotUpgradeAuthority);
    assert!(
        market.svm.get_account(&config_pda()).is_none(),
        "Mallory created the config"
    );

    // Maria creates the config and is recorded as the admin.
    init_config(&mut market);
    let config = market
        .svm
        .get_account(&config_pda())
        .expect("config exists");
    // The admin follows the 8-byte discriminator.
    assert_eq!(&config.data[8..40], market.admin.pubkey().as_ref());
}

/// A token that charges a transfer fee cannot be the stake token. Every bet
/// adds the amount staked to the event's recorded pool, while the token
/// program would keep the fee on the way into the vault. With a 1% fee, two
/// bettors staking 1,000,000 each would put 1,980,000 in the vault while the
/// event records a pool of 2,000,000. If the event were then cancelled, the
/// first refund of 1,000,000 would leave 980,000 in the vault and the second
/// bettor could not be refunded. The config refuses the token when it is
/// created, so no event can ever use it.
#[test]
fn test_initialize_config_refuses_a_token_with_a_transfer_fee() {
    let (market, result) = initialize_config_with_token_extensions_token(Some(100));
    assert_fails_with(result, BettingError::TransferFeeNotSupported);
    assert!(
        market.svm.get_account(&config_pda()).is_none(),
        "the config was created"
    );
}

/// A Token Extensions token without the transfer fee extension is accepted
/// as the stake token: a vault receives what a bettor sends.
#[test]
fn test_initialize_config_accepts_a_token_extensions_token_without_a_transfer_fee() {
    let (market, result) = initialize_config_with_token_extensions_token(None);
    result.expect("the config is created for a Token Extensions token with no transfer fee");
    let config = market
        .svm
        .get_account(&config_pda())
        .expect("config exists");
    // The stake token follows the 8-byte discriminator and the admin.
    assert_eq!(&config.data[40..72], market.mint.as_ref());
}

#[test]
fn test_full_lifecycle() {
    let mut market = setup();
    let event_id: u64 = 1;

    // Stakes chosen so the pro-rata split divides evenly (no dust):
    // Yes pool 400 (Alice 100 + Bob 300), No pool 200 (Carol). Yes wins.
    let (alice, alice_ata) = create_bettor(&mut market, 1_000);
    let (bob, bob_ata) = create_bettor(&mut market, 1_000);
    let (carol, carol_ata) = create_bettor(&mut market, 1_000);

    init_config(&mut market);

    let admin = market.admin.pubkey();
    let mint = market.mint;
    send_transaction_from_instructions(
        &mut market.svm,
        vec![
            initialize_event_ix(admin, mint, event_id, "Will it rain tomorrow?"),
            add_outcome_ix(admin, event_id, 0, "Yes"),
            add_outcome_ix(admin, event_id, 1, "No"),
            open_betting_ix(admin, event_id),
        ],
        &[&market.admin],
        &admin,
        None,
    )
    .unwrap();

    send_transaction_from_instructions(
        &mut market.svm,
        vec![place_bet_ix(
            mint,
            &alice.pubkey(),
            &alice_ata,
            event_id,
            0,
            100,
        )],
        &[&alice],
        &alice.pubkey(),
        None,
    )
    .unwrap();
    send_transaction_from_instructions(
        &mut market.svm,
        vec![place_bet_ix(
            mint,
            &bob.pubkey(),
            &bob_ata,
            event_id,
            0,
            300,
        )],
        &[&bob],
        &bob.pubkey(),
        None,
    )
    .unwrap();
    send_transaction_from_instructions(
        &mut market.svm,
        vec![place_bet_ix(
            mint,
            &carol.pubkey(),
            &carol_ata,
            event_id,
            1,
            200,
        )],
        &[&carol],
        &carol.pubkey(),
        None,
    )
    .unwrap();

    // Vault holds the entire pool.
    let vault = derive_ata(&event_pda(event_id), &mint);
    assert_eq!(get_token_account_balance(&market.svm, &vault).unwrap(), 600);
    // Alice's position is a Bet account that records her as the bettor, at
    // the offset a client filters on to list her open bets.
    let alice_bet_address = bet_pda(&outcome_pda(&event_pda(event_id), 0), &alice.pubkey());
    assert_eq!(read_bet(&market, &alice_bet_address).bettor, alice.pubkey());
    let alice_bet_data = market.svm.get_account(&alice_bet_address).unwrap().data;
    assert_eq!(
        &alice_bet_data[BET_BETTOR_OFFSET..BET_BETTOR_OFFSET + 32],
        alice.pubkey().as_ref()
    );

    // Settle to "Yes" (index 0). Losing pool 200, fee = 2% = 4, distributable = 196.
    let fee_recipient = market.fee_recipient.pubkey();
    let fee_recipient_ata = market.fee_recipient_ata;
    // Betting has closed, so the event can be settled.
    warp_to(&mut market.svm, BETTING_CLOSES_AT);
    send_transaction_from_instructions(
        &mut market.svm,
        vec![settle_event_ix(
            admin,
            mint,
            fee_recipient,
            fee_recipient_ata,
            event_id,
            0,
        )],
        &[&market.admin],
        &admin,
        None,
    )
    .unwrap();
    assert_eq!(
        get_token_account_balance(&market.svm, &fee_recipient_ata).unwrap(),
        4
    );

    // Alice: 100 + 100*196/400 = 149. Bob: 300 + 300*196/400 = 447.
    send_transaction_from_instructions(
        &mut market.svm,
        vec![claim_winnings_ix(
            mint,
            &alice.pubkey(),
            &alice_ata,
            event_id,
            0,
        )],
        &[&alice],
        &alice.pubkey(),
        None,
    )
    .unwrap();
    send_transaction_from_instructions(
        &mut market.svm,
        vec![claim_winnings_ix(
            mint,
            &bob.pubkey(),
            &bob_ata,
            event_id,
            0,
        )],
        &[&bob],
        &bob.pubkey(),
        None,
    )
    .unwrap();

    assert_eq!(
        get_token_account_balance(&market.svm, &alice_ata).unwrap(),
        1_000 - 100 + 149
    );
    assert_eq!(
        get_token_account_balance(&market.svm, &bob_ata).unwrap(),
        1_000 - 300 + 447
    );
    // Pool fully distributed: 400 stakes + 196 winnings + 4 fee = 600.
    assert_eq!(get_token_account_balance(&market.svm, &vault).unwrap(), 0);

    // Claiming closed the winners' Bet accounts.
    let winning_outcome = outcome_pda(&event_pda(event_id), 0);
    assert!(!account_is_open(
        &market,
        &bet_pda(&winning_outcome, &alice.pubkey())
    ));
    assert!(!account_is_open(
        &market,
        &bet_pda(&winning_outcome, &bob.pubkey())
    ));

    // Carol bet the losing outcome, so she has nothing to claim.
    let carol_claim = send_transaction_from_instructions(
        &mut market.svm,
        vec![claim_winnings_ix(
            mint,
            &carol.pubkey(),
            &carol_ata,
            event_id,
            1,
        )],
        &[&carol],
        &carol.pubkey(),
        None,
    );
    assert_fails_with(carol_claim, BettingError::NothingToClaim);

    // Her losing position stays open until she closes it.
    let carol_bet = bet_pda(&outcome_pda(&event_pda(event_id), 1), &carol.pubkey());
    assert!(account_is_open(&market, &carol_bet));
    send_transaction_from_instructions(
        &mut market.svm,
        vec![close_losing_bet_ix(&carol.pubkey(), event_id, 1)],
        &[&carol],
        &carol.pubkey(),
        None,
    )
    .unwrap();
    assert!(!account_is_open(&market, &carol_bet));
}

#[test]
fn test_only_admin_can_initialize_event() {
    let mut market = setup();
    init_config(&mut market);

    let admin = market.admin.pubkey();
    let mint = market.mint;
    let event_id: u64 = 7;
    let mallory = create_wallet(&mut market.svm, 10_000_000_000).unwrap();
    let result = send_transaction_from_instructions(
        &mut market.svm,
        vec![initialize_event_ix(
            mallory.pubkey(),
            mint,
            event_id,
            "Unauthorized event",
        )],
        &[&mallory],
        &mallory.pubkey(),
        None,
    );
    assert_fails_with(result, BettingError::Unauthorized);

    // Nor can anyone but the admin add an outcome to a draft, or open it.
    send_transaction_from_instructions(
        &mut market.svm,
        vec![
            initialize_event_ix(admin, mint, event_id, "Admin's event"),
            add_outcome_ix(admin, event_id, 0, "Glowbugs 3"),
            add_outcome_ix(admin, event_id, 1, "The Quiet Floor"),
        ],
        &[&market.admin],
        &admin,
        None,
    )
    .unwrap();
    let unauthorized_outcome = send_transaction_from_instructions(
        &mut market.svm,
        vec![add_outcome_ix(mallory.pubkey(), event_id, 2, "Late entry")],
        &[&mallory],
        &mallory.pubkey(),
        None,
    );
    assert_fails_with(unauthorized_outcome, BettingError::Unauthorized);
    let unauthorized_open = send_transaction_from_instructions(
        &mut market.svm,
        vec![open_betting_ix(mallory.pubkey(), event_id)],
        &[&mallory],
        &mallory.pubkey(),
        None,
    );
    assert_fails_with(unauthorized_open, BettingError::Unauthorized);
}

// Ending a market is the admin's alone: a stranger can neither settle it to
// an outcome nor cancel it, and the event stays open for the admin to settle.
#[test]
fn test_only_admin_can_settle_or_cancel_event() {
    let mut market = setup();
    let event_id: u64 = 14;
    let (alice, alice_ata) = create_bettor(&mut market, 1_000);
    let (carol, carol_ata) = create_bettor(&mut market, 1_000);

    init_config(&mut market);
    let admin = market.admin.pubkey();
    let mint = market.mint;
    let fee_recipient = market.fee_recipient.pubkey();
    let fee_recipient_ata = market.fee_recipient_ata;
    open_yes_no_market(&mut market, event_id, "Will it rain on Sunday?");
    place_bet(&mut market, &alice, &alice_ata, event_id, 0, 100);
    place_bet(&mut market, &carol, &carol_ata, event_id, 1, 200);

    let mallory = create_wallet(&mut market.svm, 10_000_000_000).unwrap();
    let unauthorized_cancel = send_transaction_from_instructions(
        &mut market.svm,
        vec![cancel_event_ix(mallory.pubkey(), event_id)],
        &[&mallory],
        &mallory.pubkey(),
        None,
    );
    assert_fails_with(unauthorized_cancel, BettingError::Unauthorized);

    // Betting has closed, so the only thing stopping Mallory is the signer.
    warp_to(&mut market.svm, BETTING_CLOSES_AT);
    let unauthorized_settle = send_transaction_from_instructions(
        &mut market.svm,
        vec![settle_event_ix(
            mallory.pubkey(),
            mint,
            fee_recipient,
            fee_recipient_ata,
            event_id,
            0,
        )],
        &[&mallory],
        &mallory.pubkey(),
        None,
    );
    assert_fails_with(unauthorized_settle, BettingError::Unauthorized);
    assert!(read_event(&market, event_id).status == EventStatus::Open);
    assert_eq!(
        get_token_account_balance(&market.svm, &fee_recipient_ata).unwrap(),
        0
    );

    // The admin settles the same event, so the refusals were the signer's.
    settle(&mut market, event_id, 0);
    assert!(read_event(&market, event_id).status == EventStatus::Settled);
}

#[test]
fn test_cannot_bet_after_settle() {
    let mut market = setup();
    let event_id: u64 = 2;
    let (alice, alice_ata) = create_bettor(&mut market, 1_000);
    let (bob, bob_ata) = create_bettor(&mut market, 1_000);

    init_config(&mut market);
    let admin = market.admin.pubkey();
    let mint = market.mint;
    let fee_recipient = market.fee_recipient.pubkey();
    let fee_recipient_ata = market.fee_recipient_ata;
    send_transaction_from_instructions(
        &mut market.svm,
        vec![
            initialize_event_ix(admin, mint, event_id, "Coin flip"),
            add_outcome_ix(admin, event_id, 0, "Heads"),
            add_outcome_ix(admin, event_id, 1, "Tails"),
            open_betting_ix(admin, event_id),
        ],
        &[&market.admin],
        &admin,
        None,
    )
    .unwrap();
    send_transaction_from_instructions(
        &mut market.svm,
        vec![place_bet_ix(
            mint,
            &alice.pubkey(),
            &alice_ata,
            event_id,
            0,
            100,
        )],
        &[&alice],
        &alice.pubkey(),
        None,
    )
    .unwrap();
    // Betting has closed, so the event can be settled.
    warp_to(&mut market.svm, BETTING_CLOSES_AT);
    send_transaction_from_instructions(
        &mut market.svm,
        vec![settle_event_ix(
            admin,
            mint,
            fee_recipient,
            fee_recipient_ata,
            event_id,
            0,
        )],
        &[&market.admin],
        &admin,
        None,
    )
    .unwrap();

    let late_bet = send_transaction_from_instructions(
        &mut market.svm,
        vec![place_bet_ix(
            mint,
            &bob.pubkey(),
            &bob_ata,
            event_id,
            1,
            100,
        )],
        &[&bob],
        &bob.pubkey(),
        None,
    );
    assert_fails_with(late_bet, BettingError::EventNotOpen);
}

#[test]
fn test_double_claim_fails() {
    let mut market = setup();
    let event_id: u64 = 3;
    let (alice, alice_ata) = create_bettor(&mut market, 1_000);
    let (carol, carol_ata) = create_bettor(&mut market, 1_000);

    init_config(&mut market);
    let admin = market.admin.pubkey();
    let mint = market.mint;
    let fee_recipient = market.fee_recipient.pubkey();
    let fee_recipient_ata = market.fee_recipient_ata;
    send_transaction_from_instructions(
        &mut market.svm,
        vec![
            initialize_event_ix(admin, mint, event_id, "Match winner"),
            add_outcome_ix(admin, event_id, 0, "Home"),
            add_outcome_ix(admin, event_id, 1, "Away"),
            open_betting_ix(admin, event_id),
        ],
        &[&market.admin],
        &admin,
        None,
    )
    .unwrap();
    send_transaction_from_instructions(
        &mut market.svm,
        vec![place_bet_ix(
            mint,
            &alice.pubkey(),
            &alice_ata,
            event_id,
            0,
            100,
        )],
        &[&alice],
        &alice.pubkey(),
        None,
    )
    .unwrap();
    send_transaction_from_instructions(
        &mut market.svm,
        vec![place_bet_ix(
            mint,
            &carol.pubkey(),
            &carol_ata,
            event_id,
            1,
            100,
        )],
        &[&carol],
        &carol.pubkey(),
        None,
    )
    .unwrap();
    // Betting has closed, so the event can be settled.
    warp_to(&mut market.svm, BETTING_CLOSES_AT);
    send_transaction_from_instructions(
        &mut market.svm,
        vec![settle_event_ix(
            admin,
            mint,
            fee_recipient,
            fee_recipient_ata,
            event_id,
            0,
        )],
        &[&market.admin],
        &admin,
        None,
    )
    .unwrap();

    send_transaction_from_instructions(
        &mut market.svm,
        vec![claim_winnings_ix(
            mint,
            &alice.pubkey(),
            &alice_ata,
            event_id,
            0,
        )],
        &[&alice],
        &alice.pubkey(),
        None,
    )
    .unwrap();
    // A fresh blockhash so the second claim is a distinct transaction.
    market.svm.expire_blockhash();
    let second = send_transaction_from_instructions(
        &mut market.svm,
        vec![claim_winnings_ix(
            mint,
            &alice.pubkey(),
            &alice_ata,
            event_id,
            0,
        )],
        &[&alice],
        &alice.pubkey(),
        None,
    );
    // The first claim closed the Bet account (`close = bettor`), so the second
    // transaction passes an address with no lamports and no data. Anchor
    // refuses it while loading the accounts, before the handler runs: an
    // address with no lamports that the system program owns is reported as
    // the runtime's `UninitializedAccount` rather than a `BettingError`.
    assert_fails_with_text(second, "UninitializedAccount");
}

#[test]
fn test_settle_outcome_without_bets_fails() {
    let mut market = setup();
    let event_id: u64 = 4;
    let (alice, alice_ata) = create_bettor(&mut market, 1_000);

    init_config(&mut market);
    let admin = market.admin.pubkey();
    let mint = market.mint;
    let fee_recipient = market.fee_recipient.pubkey();
    let fee_recipient_ata = market.fee_recipient_ata;
    send_transaction_from_instructions(
        &mut market.svm,
        vec![
            initialize_event_ix(admin, mint, event_id, "Two horse race"),
            add_outcome_ix(admin, event_id, 0, "Horse A"),
            add_outcome_ix(admin, event_id, 1, "Horse B"),
            open_betting_ix(admin, event_id),
        ],
        &[&market.admin],
        &admin,
        None,
    )
    .unwrap();
    // Everyone bets Horse A; Horse B has no bets.
    send_transaction_from_instructions(
        &mut market.svm,
        vec![place_bet_ix(
            mint,
            &alice.pubkey(),
            &alice_ata,
            event_id,
            0,
            100,
        )],
        &[&alice],
        &alice.pubkey(),
        None,
    )
    .unwrap();

    // Betting has closed, so the event can be settled.
    warp_to(&mut market.svm, BETTING_CLOSES_AT);
    let result = send_transaction_from_instructions(
        &mut market.svm,
        vec![settle_event_ix(
            admin,
            mint,
            fee_recipient,
            fee_recipient_ata,
            event_id,
            1,
        )],
        &[&market.admin],
        &admin,
        None,
    );
    assert_fails_with(result, BettingError::OutcomeHasNoBets);
}

#[test]
fn test_cancel_and_refund() {
    let mut market = setup();
    let event_id: u64 = 5;
    let (alice, alice_ata) = create_bettor(&mut market, 1_000);
    let (carol, carol_ata) = create_bettor(&mut market, 1_000);

    init_config(&mut market);
    let admin = market.admin.pubkey();
    let mint = market.mint;
    send_transaction_from_instructions(
        &mut market.svm,
        vec![
            initialize_event_ix(admin, mint, event_id, "Voided event"),
            add_outcome_ix(admin, event_id, 0, "A"),
            add_outcome_ix(admin, event_id, 1, "B"),
            open_betting_ix(admin, event_id),
        ],
        &[&market.admin],
        &admin,
        None,
    )
    .unwrap();
    send_transaction_from_instructions(
        &mut market.svm,
        vec![place_bet_ix(
            mint,
            &alice.pubkey(),
            &alice_ata,
            event_id,
            0,
            250,
        )],
        &[&alice],
        &alice.pubkey(),
        None,
    )
    .unwrap();
    send_transaction_from_instructions(
        &mut market.svm,
        vec![place_bet_ix(
            mint,
            &carol.pubkey(),
            &carol_ata,
            event_id,
            1,
            750,
        )],
        &[&carol],
        &carol.pubkey(),
        None,
    )
    .unwrap();

    send_transaction_from_instructions(
        &mut market.svm,
        vec![cancel_event_ix(admin, event_id)],
        &[&market.admin],
        &admin,
        None,
    )
    .unwrap();

    let alice_bet = bet_pda(&outcome_pda(&event_pda(event_id), 0), &alice.pubkey());
    assert!(account_is_open(&market, &alice_bet));

    send_transaction_from_instructions(
        &mut market.svm,
        vec![claim_refund_ix(
            mint,
            &alice.pubkey(),
            &alice_ata,
            event_id,
            0,
        )],
        &[&alice],
        &alice.pubkey(),
        None,
    )
    .unwrap();

    // The refund closed Alice's Bet account.
    assert!(!account_is_open(&market, &alice_bet));

    // Carol's refund is still outstanding, so the event's accounts stay.
    let outcome_still_in_use = send_transaction_from_instructions(
        &mut market.svm,
        vec![close_outcome_ix(admin, event_id, 0)],
        &[&market.admin],
        &admin,
        None,
    );
    assert_fails_with(outcome_still_in_use, BettingError::BetsStillOpen);
    assert_eq!(read_event(&market, event_id).open_bets, 1);

    send_transaction_from_instructions(
        &mut market.svm,
        vec![claim_refund_ix(
            mint,
            &carol.pubkey(),
            &carol_ata,
            event_id,
            1,
        )],
        &[&carol],
        &carol.pubkey(),
        None,
    )
    .unwrap();

    // Both bettors made whole; no fee on a cancelled event.
    assert_eq!(
        get_token_account_balance(&market.svm, &alice_ata).unwrap(),
        1_000
    );
    assert_eq!(
        get_token_account_balance(&market.svm, &carol_ata).unwrap(),
        1_000
    );
    let vault = derive_ata(&event_pda(event_id), &mint);
    assert_eq!(get_token_account_balance(&market.svm, &vault).unwrap(), 0);

    // With every stake refunded the admin closes the outcomes and the event.
    // The vault was empty, so the fee recipient receives nothing.
    assert_eq!(read_event(&market, event_id).open_bets, 0);
    let vault_balance_at_close = close_outcomes_and_event(&mut market, event_id, 2);
    assert_eq!(vault_balance_at_close, 0);
    assert_eq!(
        get_token_account_balance(&market.svm, &market.fee_recipient_ata).unwrap(),
        0
    );
}

/// `claim_refund` and `claim_winnings` pay out of the event's vault for the
/// betting token the config names. The event also has a token account
/// address for every other token, and anyone can create and fund one. Alice
/// stakes 250 of the betting token, the event is cancelled, and she makes a
/// token of her own, funds the event's token account for it with 250, and
/// asks for her refund in that token. If the program paid it, her bet would
/// close and her 250 of the betting token would stay in the real vault for
/// the fee recipient to collect when the event closes. Both instructions
/// refuse a token that is not the config's.
#[test]
fn test_claims_refuse_a_token_that_is_not_the_betting_token() {
    let mut market = setup();
    let event_id: u64 = 12;
    let (alice, alice_ata) = create_bettor(&mut market, 1_000);
    let (carol, carol_ata) = create_bettor(&mut market, 1_000);

    init_config(&mut market);
    let admin = market.admin.pubkey();
    let mint = market.mint;
    open_yes_no_market(&mut market, event_id, "Voided event");
    place_bet(&mut market, &alice, &alice_ata, event_id, 0, 250);
    place_bet(&mut market, &carol, &carol_ata, event_id, 1, 750);

    // Alice's own token, 250 of it in the event's token account for that
    // token and none in her own.
    let other_mint = create_token_mint(&mut market.svm, &alice, DECIMALS, None, None).unwrap();
    let event = event_pda(event_id);
    let other_vault =
        create_associated_token_account(&mut market.svm, &event, &other_mint, &alice, None)
            .unwrap();
    mint_tokens_to_token_account(
        &mut market.svm,
        &other_mint,
        &other_vault,
        250,
        &alice,
        None,
    )
    .unwrap();
    let alice_other_ata = create_associated_token_account(
        &mut market.svm,
        &alice.pubkey(),
        &other_mint,
        &alice,
        None,
    )
    .unwrap();

    send_transaction_from_instructions(
        &mut market.svm,
        vec![cancel_event_ix(admin, event_id)],
        &[&market.admin],
        &admin,
        None,
    )
    .unwrap();

    let refund_in_other_token = send_transaction_from_instructions(
        &mut market.svm,
        vec![claim_refund_ix(
            other_mint,
            &alice.pubkey(),
            &alice_other_ata,
            event_id,
            0,
        )],
        &[&alice],
        &alice.pubkey(),
        None,
    );
    assert_fails_with_text(refund_in_other_token, WRONG_TOKEN_ERROR);
    let winnings_in_other_token = send_transaction_from_instructions(
        &mut market.svm,
        vec![claim_winnings_ix(
            other_mint,
            &alice.pubkey(),
            &alice_other_ata,
            event_id,
            0,
        )],
        &[&alice],
        &alice.pubkey(),
        None,
    );
    assert_fails_with_text(winnings_in_other_token, WRONG_TOKEN_ERROR);

    // Nothing moved: Alice's bet is open and both vaults hold what they held.
    let alice_bet = bet_pda(&outcome_pda(&event, 0), &alice.pubkey());
    assert!(account_is_open(&market, &alice_bet));
    assert_eq!(
        get_token_account_balance(&market.svm, &other_vault).unwrap(),
        250
    );
    assert_eq!(
        get_token_account_balance(&market.svm, &derive_ata(&event, &mint)).unwrap(),
        1_000
    );

    // The refund in the betting token still works.
    send_transaction_from_instructions(
        &mut market.svm,
        vec![claim_refund_ix(
            mint,
            &alice.pubkey(),
            &alice_ata,
            event_id,
            0,
        )],
        &[&alice],
        &alice.pubkey(),
        None,
    )
    .unwrap();
    assert_eq!(
        get_token_account_balance(&market.svm, &alice_ata).unwrap(),
        1_000
    );
}

#[test]
fn test_close_losing_bet_only_after_settle_and_only_for_losers() {
    let mut market = setup();
    let event_id: u64 = 6;
    let (alice, alice_ata) = create_bettor(&mut market, 1_000);
    let (carol, carol_ata) = create_bettor(&mut market, 1_000);

    init_config(&mut market);
    let admin = market.admin.pubkey();
    let mint = market.mint;
    let fee_recipient = market.fee_recipient.pubkey();
    let fee_recipient_ata = market.fee_recipient_ata;
    send_transaction_from_instructions(
        &mut market.svm,
        vec![
            initialize_event_ix(admin, mint, event_id, "Derby winner"),
            add_outcome_ix(admin, event_id, 0, "Red"),
            add_outcome_ix(admin, event_id, 1, "Blue"),
            open_betting_ix(admin, event_id),
        ],
        &[&market.admin],
        &admin,
        None,
    )
    .unwrap();
    send_transaction_from_instructions(
        &mut market.svm,
        vec![place_bet_ix(
            mint,
            &alice.pubkey(),
            &alice_ata,
            event_id,
            0,
            100,
        )],
        &[&alice],
        &alice.pubkey(),
        None,
    )
    .unwrap();
    send_transaction_from_instructions(
        &mut market.svm,
        vec![place_bet_ix(
            mint,
            &carol.pubkey(),
            &carol_ata,
            event_id,
            1,
            100,
        )],
        &[&carol],
        &carol.pubkey(),
        None,
    )
    .unwrap();

    // The event is still open, so no position is a losing one yet.
    let premature_close = send_transaction_from_instructions(
        &mut market.svm,
        vec![close_losing_bet_ix(&carol.pubkey(), event_id, 1)],
        &[&carol],
        &carol.pubkey(),
        None,
    );
    assert_fails_with(premature_close, BettingError::EventNotSettled);

    // Betting has closed, so the event can be settled.
    warp_to(&mut market.svm, BETTING_CLOSES_AT);
    send_transaction_from_instructions(
        &mut market.svm,
        vec![settle_event_ix(
            admin,
            mint,
            fee_recipient,
            fee_recipient_ata,
            event_id,
            0,
        )],
        &[&market.admin],
        &admin,
        None,
    )
    .unwrap();

    // Alice won; her bet must be closed via claim_winnings, not discarded.
    let winner_close = send_transaction_from_instructions(
        &mut market.svm,
        vec![close_losing_bet_ix(&alice.pubkey(), event_id, 0)],
        &[&alice],
        &alice.pubkey(),
        None,
    );
    assert_fails_with(winner_close, BettingError::BetWon);
    let alice_bet = bet_pda(&outcome_pda(&event_pda(event_id), 0), &alice.pubkey());
    assert!(account_is_open(&market, &alice_bet));

    // Carol lost; closing returns her Bet account's rent. A fresh blockhash so this is
    // a distinct transaction from her premature attempt above.
    market.svm.expire_blockhash();
    send_transaction_from_instructions(
        &mut market.svm,
        vec![close_losing_bet_ix(&carol.pubkey(), event_id, 1)],
        &[&carol],
        &carol.pubkey(),
        None,
    )
    .unwrap();
    let carol_bet = bet_pda(&outcome_pda(&event_pda(event_id), 1), &carol.pubkey());
    assert!(!account_is_open(&market, &carol_bet));
}

// A wallet can hold as many open positions as it likes: forty bets across
// forty outcomes, plus one on another market, all land. The program keeps no
// per-wallet index of open bets, so there is no list to fill.
#[test]
fn test_no_cap_on_open_bets_per_wallet() {
    const STAKE: u64 = 10;
    const OUTCOME_COUNT: u8 = 40;
    let mut market = setup();
    let wide_event_id: u64 = 7;
    let second_event_id: u64 = 8;
    let (alice, alice_ata) = create_bettor(&mut market, (OUTCOME_COUNT as u64 + 1) * STAKE);

    init_config(&mut market);
    let admin = market.admin.pubkey();
    let mint = market.mint;

    send_transaction_from_instructions(
        &mut market.svm,
        vec![initialize_event_ix(
            admin,
            mint,
            wide_event_id,
            "Wide field",
        )],
        &[&market.admin],
        &admin,
        None,
    )
    .unwrap();
    for index in 0..OUTCOME_COUNT {
        send_transaction_from_instructions(
            &mut market.svm,
            vec![add_outcome_ix(
                admin,
                wide_event_id,
                index,
                &format!("Runner {index}"),
            )],
            &[&market.admin],
            &admin,
            None,
        )
        .unwrap();
    }
    send_transaction_from_instructions(
        &mut market.svm,
        vec![open_betting_ix(admin, wide_event_id)],
        &[&market.admin],
        &admin,
        None,
    )
    .unwrap();
    send_transaction_from_instructions(
        &mut market.svm,
        vec![
            initialize_event_ix(admin, mint, second_event_id, "Second market"),
            add_outcome_ix(admin, second_event_id, 0, "Yes"),
            add_outcome_ix(admin, second_event_id, 1, "No"),
            open_betting_ix(admin, second_event_id),
        ],
        &[&market.admin],
        &admin,
        None,
    )
    .unwrap();

    for index in 0..OUTCOME_COUNT {
        send_transaction_from_instructions(
            &mut market.svm,
            vec![place_bet_ix(
                mint,
                &alice.pubkey(),
                &alice_ata,
                wide_event_id,
                index,
                STAKE,
            )],
            &[&alice],
            &alice.pubkey(),
            None,
        )
        .unwrap();
    }
    send_transaction_from_instructions(
        &mut market.svm,
        vec![place_bet_ix(
            mint,
            &alice.pubkey(),
            &alice_ata,
            second_event_id,
            0,
            STAKE,
        )],
        &[&alice],
        &alice.pubkey(),
        None,
    )
    .unwrap();

    for index in 0..OUTCOME_COUNT {
        let bet = bet_pda(
            &outcome_pda(&event_pda(wide_event_id), index),
            &alice.pubkey(),
        );
        assert!(account_is_open(&market, &bet), "bet {index} must be open");
    }
    let other_market_bet = bet_pda(
        &outcome_pda(&event_pda(second_event_id), 0),
        &alice.pubkey(),
    );
    assert!(account_is_open(&market, &other_market_bet));
    assert_eq!(
        get_token_account_balance(&market.svm, &alice_ata).unwrap(),
        0
    );
}

// The outcome list is final once betting opens, and nobody can bet before it
// is. A bet on a draft would otherwise let anyone freeze a half-built market,
// and an outcome added after a bet would change the question under it.
#[test]
fn test_outcomes_lock_when_betting_opens() {
    let mut market = setup();
    let event_id: u64 = 9;
    let (alice, alice_ata) = create_bettor(&mut market, 1_000);

    init_config(&mut market);
    let admin = market.admin.pubkey();
    let mint = market.mint;
    send_transaction_from_instructions(
        &mut market.svm,
        vec![
            initialize_event_ix(admin, mint, event_id, "Top-grossing film"),
            add_outcome_ix(admin, event_id, 0, "Glowbugs 3"),
        ],
        &[&market.admin],
        &admin,
        None,
    )
    .unwrap();

    // The draft has one outcome and no bettor can touch it yet.
    let early_bet = send_transaction_from_instructions(
        &mut market.svm,
        vec![place_bet_ix(
            mint,
            &alice.pubkey(),
            &alice_ata,
            event_id,
            0,
            100,
        )],
        &[&alice],
        &alice.pubkey(),
        None,
    );
    assert_fails_with(early_bet, BettingError::EventNotOpen);

    // The admin finishes the list and opens the market.
    send_transaction_from_instructions(
        &mut market.svm,
        vec![
            add_outcome_ix(admin, event_id, 1, "The Quiet Floor"),
            open_betting_ix(admin, event_id),
        ],
        &[&market.admin],
        &admin,
        None,
    )
    .unwrap();

    // Now the list is fixed, with or without money in the pool.
    let late_outcome = send_transaction_from_instructions(
        &mut market.svm,
        vec![add_outcome_ix(admin, event_id, 2, "Late entry")],
        &[&market.admin],
        &admin,
        None,
    );
    assert_fails_with(late_outcome, BettingError::EventNotDraft);

    // Opening twice is refused too.
    let reopen = send_transaction_from_instructions(
        &mut market.svm,
        vec![open_betting_ix(admin, event_id)],
        &[&market.admin],
        &admin,
        None,
    );
    assert_fails_with(reopen, BettingError::EventNotDraft);
}

#[test]
fn test_open_betting_needs_two_outcomes() {
    let mut market = setup();
    let event_id: u64 = 10;

    init_config(&mut market);
    let admin = market.admin.pubkey();
    let mint = market.mint;
    send_transaction_from_instructions(
        &mut market.svm,
        vec![
            initialize_event_ix(admin, mint, event_id, "One horse race"),
            add_outcome_ix(admin, event_id, 0, "The only horse"),
        ],
        &[&market.admin],
        &admin,
        None,
    )
    .unwrap();

    let result = send_transaction_from_instructions(
        &mut market.svm,
        vec![open_betting_ix(admin, event_id)],
        &[&market.admin],
        &admin,
        None,
    );
    assert_fails_with(result, BettingError::NotEnoughOutcomes);

    // Only the admin can open a market.
    send_transaction_from_instructions(
        &mut market.svm,
        vec![add_outcome_ix(admin, event_id, 1, "A second horse")],
        &[&market.admin],
        &admin,
        None,
    )
    .unwrap();
    let mallory = create_wallet(&mut market.svm, 10_000_000_000).unwrap();
    let unauthorized = send_transaction_from_instructions(
        &mut market.svm,
        vec![open_betting_ix(mallory.pubkey(), event_id)],
        &[&mallory],
        &mallory.pubkey(),
        None,
    );
    assert_fails_with(unauthorized, BettingError::Unauthorized);
}

// Bets land strictly before the close time and settlement only at or after
// it, so there is no second at which someone who knows the result can still
// stake, and none at which the admin can end the market early.
#[test]
fn test_betting_closes_at_close_time() {
    let mut market = setup();
    let event_id: u64 = 11;
    let (alice, alice_ata) = create_bettor(&mut market, 1_000);
    let (carol, carol_ata) = create_bettor(&mut market, 1_000);

    init_config(&mut market);
    let admin = market.admin.pubkey();
    let mint = market.mint;
    let fee_recipient = market.fee_recipient.pubkey();
    let fee_recipient_ata = market.fee_recipient_ata;
    send_transaction_from_instructions(
        &mut market.svm,
        vec![
            initialize_event_ix(admin, mint, event_id, "Final score"),
            add_outcome_ix(admin, event_id, 0, "Home"),
            add_outcome_ix(admin, event_id, 1, "Away"),
            open_betting_ix(admin, event_id),
        ],
        &[&market.admin],
        &admin,
        None,
    )
    .unwrap();

    // One second before the close, a bet still lands...
    warp_to(&mut market.svm, BETTING_CLOSES_AT - 1);
    send_transaction_from_instructions(
        &mut market.svm,
        vec![place_bet_ix(
            mint,
            &alice.pubkey(),
            &alice_ata,
            event_id,
            0,
            100,
        )],
        &[&alice],
        &alice.pubkey(),
        None,
    )
    .unwrap();

    // ...and the admin cannot settle yet.
    let early_settle = send_transaction_from_instructions(
        &mut market.svm,
        vec![settle_event_ix(
            admin,
            mint,
            fee_recipient,
            fee_recipient_ata,
            event_id,
            0,
        )],
        &[&market.admin],
        &admin,
        None,
    );
    assert_fails_with(early_settle, BettingError::BettingStillOpen);

    // At the close time, betting stops, even though the event is still Open.
    warp_to(&mut market.svm, BETTING_CLOSES_AT);
    let late_bet = send_transaction_from_instructions(
        &mut market.svm,
        vec![place_bet_ix(
            mint,
            &carol.pubkey(),
            &carol_ata,
            event_id,
            1,
            100,
        )],
        &[&carol],
        &carol.pubkey(),
        None,
    );
    assert_fails_with(late_bet, BettingError::BettingClosed);

    send_transaction_from_instructions(
        &mut market.svm,
        vec![settle_event_ix(
            admin,
            mint,
            fee_recipient,
            fee_recipient_ata,
            event_id,
            0,
        )],
        &[&market.admin],
        &admin,
        None,
    )
    .unwrap();
}

#[test]
fn test_close_time_must_be_in_the_future() {
    let mut market = setup();
    init_config(&mut market);
    let admin = market.admin.pubkey();
    let mint = market.mint;

    let result = send_transaction_from_instructions(
        &mut market.svm,
        vec![initialize_event_closing_at_ix(
            admin,
            mint,
            12,
            "Already over",
            START_TIME,
        )],
        &[&market.admin],
        &admin,
        None,
    );
    assert_fails_with(result, BettingError::CloseTimeInPast);
}

// Sets up a two-outcome market ("Yes" at index 0, "No" at index 1) on
// `event_id` and opens it to bets.
fn open_yes_no_market(market: &mut Market, event_id: u64, description: &str) {
    let admin = market.admin.pubkey();
    let mint = market.mint;
    send_transaction_from_instructions(
        &mut market.svm,
        vec![
            initialize_event_ix(admin, mint, event_id, description),
            add_outcome_ix(admin, event_id, 0, "Yes"),
            add_outcome_ix(admin, event_id, 1, "No"),
            open_betting_ix(admin, event_id),
        ],
        &[&market.admin],
        &admin,
        None,
    )
    .unwrap();
}

fn place_bet(
    market: &mut Market,
    bettor: &Keypair,
    bettor_ata: &Address,
    event_id: u64,
    outcome_index: u8,
    amount: u64,
) {
    let mint = market.mint;
    send_transaction_from_instructions(
        &mut market.svm,
        vec![place_bet_ix(
            mint,
            &bettor.pubkey(),
            bettor_ata,
            event_id,
            outcome_index,
            amount,
        )],
        &[bettor],
        &bettor.pubkey(),
        None,
    )
    .unwrap();
}

// Settles `event_id` to `winning_outcome_index` once betting has closed.
fn settle(market: &mut Market, event_id: u64, winning_outcome_index: u8) {
    let admin = market.admin.pubkey();
    let mint = market.mint;
    let fee_recipient = market.fee_recipient.pubkey();
    let fee_recipient_ata = market.fee_recipient_ata;
    warp_to(&mut market.svm, BETTING_CLOSES_AT);
    send_transaction_from_instructions(
        &mut market.svm,
        vec![settle_event_ix(
            admin,
            mint,
            fee_recipient,
            fee_recipient_ata,
            event_id,
            winning_outcome_index,
        )],
        &[&market.admin],
        &admin,
        None,
    )
    .unwrap();
}

// The whole lifecycle through to every account closing. Stakes are chosen so
// the pro-rata split does not divide evenly: Yes pool 300 (Alice 100 in two
// bets, Bob 200), No pool 250 (Carol). Yes wins: losing pool 250, fee 5,
// distributable 245; Alice gets floor(100 * 245 / 300) = 81 and Bob
// floor(200 * 245 / 300) = 163, so one minor unit of dust stays in the vault
// until `close_event` pays it to the fee recipient.
#[test]
fn test_close_event_pays_dust_to_fee_recipient_and_returns_rent() {
    let mut market = setup();
    let event_id: u64 = 13;
    let (alice, alice_ata) = create_bettor(&mut market, 1_000);
    let (bob, bob_ata) = create_bettor(&mut market, 1_000);
    let (carol, carol_ata) = create_bettor(&mut market, 1_000);

    init_config(&mut market);
    let admin = market.admin.pubkey();
    let mint = market.mint;
    let fee_recipient = market.fee_recipient.pubkey();
    let fee_recipient_ata = market.fee_recipient_ata;
    open_yes_no_market(&mut market, event_id, "Top-grossing film");

    // Alice's second bet tops up her existing Bet account rather than
    // creating another, so it counts once among the open bets.
    place_bet(&mut market, &alice, &alice_ata, event_id, 0, 60);
    place_bet(&mut market, &alice, &alice_ata, event_id, 0, 40);
    place_bet(&mut market, &bob, &bob_ata, event_id, 0, 200);
    place_bet(&mut market, &carol, &carol_ata, event_id, 1, 250);
    let event = read_event(&market, event_id);
    assert_eq!(event.open_bets, 3);
    assert_eq!(event.open_outcomes, 2);
    assert_eq!(event.total_pool, 550);

    settle(&mut market, event_id, 0);
    assert_eq!(
        get_token_account_balance(&market.svm, &fee_recipient_ata).unwrap(),
        5
    );

    // Carol closes her losing bet; Alice and Bob claim.
    send_transaction_from_instructions(
        &mut market.svm,
        vec![close_losing_bet_ix(&carol.pubkey(), event_id, 1)],
        &[&carol],
        &carol.pubkey(),
        None,
    )
    .unwrap();
    assert_eq!(read_event(&market, event_id).open_bets, 2);
    for (winner, winner_ata) in [(&alice, &alice_ata), (&bob, &bob_ata)] {
        send_transaction_from_instructions(
            &mut market.svm,
            vec![claim_winnings_ix(
                mint,
                &winner.pubkey(),
                winner_ata,
                event_id,
                0,
            )],
            &[winner],
            &winner.pubkey(),
            None,
        )
        .unwrap();
    }
    assert_eq!(
        get_token_account_balance(&market.svm, &alice_ata).unwrap(),
        1_000 - 100 + 181
    );
    assert_eq!(
        get_token_account_balance(&market.svm, &bob_ata).unwrap(),
        1_000 - 200 + 363
    );
    assert_eq!(read_event(&market, event_id).open_bets, 0);

    // The two floors left one minor unit in the vault.
    let vault = derive_ata(&event_pda(event_id), &mint);
    assert_eq!(get_token_account_balance(&market.svm, &vault).unwrap(), 1);

    // Outcome accounts close before the event does.
    let outcomes_still_open = send_transaction_from_instructions(
        &mut market.svm,
        vec![close_event_ix(
            admin,
            mint,
            fee_recipient,
            fee_recipient_ata,
            event_id,
        )],
        &[&market.admin],
        &admin,
        None,
    );
    assert_fails_with(outcomes_still_open, BettingError::OutcomesStillOpen);

    let vault_balance_at_close = close_outcomes_and_event(&mut market, event_id, 2);
    assert_eq!(vault_balance_at_close, 1);
    // The dust joined the fee: 5 + 1.
    assert_eq!(
        get_token_account_balance(&market.svm, &fee_recipient_ata).unwrap(),
        6
    );
}

// A settled event keeps its Event and Outcome accounts while any Bet account
// of it is open. The claim and the losing-bet close read only the event and
// the bet, so the outcome half is an ordering rule: an Outcome stays open
// for as long as any Bet of the event names it by address.
#[test]
fn test_close_event_refused_while_a_bet_is_open() {
    let mut market = setup();
    let event_id: u64 = 14;
    let (alice, alice_ata) = create_bettor(&mut market, 1_000);
    let (carol, carol_ata) = create_bettor(&mut market, 1_000);

    init_config(&mut market);
    let admin = market.admin.pubkey();
    let mint = market.mint;
    let fee_recipient = market.fee_recipient.pubkey();
    let fee_recipient_ata = market.fee_recipient_ata;
    open_yes_no_market(&mut market, event_id, "Match winner");
    place_bet(&mut market, &alice, &alice_ata, event_id, 0, 100);
    place_bet(&mut market, &carol, &carol_ata, event_id, 1, 300);
    settle(&mut market, event_id, 0);

    // Alice has claimed; Carol's losing bet is still open.
    send_transaction_from_instructions(
        &mut market.svm,
        vec![claim_winnings_ix(
            mint,
            &alice.pubkey(),
            &alice_ata,
            event_id,
            0,
        )],
        &[&alice],
        &alice.pubkey(),
        None,
    )
    .unwrap();
    assert_eq!(read_event(&market, event_id).open_bets, 1);

    let event_close = send_transaction_from_instructions(
        &mut market.svm,
        vec![close_event_ix(
            admin,
            mint,
            fee_recipient,
            fee_recipient_ata,
            event_id,
        )],
        &[&market.admin],
        &admin,
        None,
    );
    assert_fails_with(event_close, BettingError::BetsStillOpen);
    let outcome_close = send_transaction_from_instructions(
        &mut market.svm,
        vec![close_outcome_ix(admin, event_id, 1)],
        &[&market.admin],
        &admin,
        None,
    );
    assert_fails_with(outcome_close, BettingError::BetsStillOpen);

    // Once Carol closes her bet, everything else can close.
    send_transaction_from_instructions(
        &mut market.svm,
        vec![close_losing_bet_ix(&carol.pubkey(), event_id, 1)],
        &[&carol],
        &carol.pubkey(),
        None,
    )
    .unwrap();
    close_outcomes_and_event(&mut market, event_id, 2);
}

// A draft or open event has not finished, so its accounts cannot close,
// even when nobody has bet. Cancelling it is what lets it close.
#[test]
fn test_close_event_refused_while_event_is_open() {
    let mut market = setup();
    let event_id: u64 = 15;

    init_config(&mut market);
    let admin = market.admin.pubkey();
    let mint = market.mint;
    let fee_recipient = market.fee_recipient.pubkey();
    let fee_recipient_ata = market.fee_recipient_ata;
    send_transaction_from_instructions(
        &mut market.svm,
        vec![
            initialize_event_ix(admin, mint, event_id, "Never bet on"),
            add_outcome_ix(admin, event_id, 0, "Yes"),
            add_outcome_ix(admin, event_id, 1, "No"),
        ],
        &[&market.admin],
        &admin,
        None,
    )
    .unwrap();

    // As a draft...
    let draft_close = send_transaction_from_instructions(
        &mut market.svm,
        vec![close_event_ix(
            admin,
            mint,
            fee_recipient,
            fee_recipient_ata,
            event_id,
        )],
        &[&market.admin],
        &admin,
        None,
    );
    assert_fails_with(draft_close, BettingError::EventNotFinished);
    let draft_outcome_close = send_transaction_from_instructions(
        &mut market.svm,
        vec![close_outcome_ix(admin, event_id, 0)],
        &[&market.admin],
        &admin,
        None,
    );
    assert_fails_with(draft_outcome_close, BettingError::EventNotFinished);

    // ...and once open. A fresh blockhash so this is a distinct transaction
    // from the draft attempt above.
    send_transaction_from_instructions(
        &mut market.svm,
        vec![open_betting_ix(admin, event_id)],
        &[&market.admin],
        &admin,
        None,
    )
    .unwrap();
    market.svm.expire_blockhash();
    let open_close = send_transaction_from_instructions(
        &mut market.svm,
        vec![close_event_ix(
            admin,
            mint,
            fee_recipient,
            fee_recipient_ata,
            event_id,
        )],
        &[&market.admin],
        &admin,
        None,
    );
    assert_fails_with(open_close, BettingError::EventNotFinished);

    // Cancelled with no bets, it closes straight away.
    send_transaction_from_instructions(
        &mut market.svm,
        vec![cancel_event_ix(admin, event_id)],
        &[&market.admin],
        &admin,
        None,
    )
    .unwrap();
    let vault_balance_at_close = close_outcomes_and_event(&mut market, event_id, 2);
    assert_eq!(vault_balance_at_close, 0);
}

#[test]
fn test_only_admin_can_close_outcomes_and_event() {
    let mut market = setup();
    let event_id: u64 = 16;
    let (alice, alice_ata) = create_bettor(&mut market, 1_000);
    let (carol, carol_ata) = create_bettor(&mut market, 1_000);

    init_config(&mut market);
    let mint = market.mint;
    let fee_recipient = market.fee_recipient.pubkey();
    let fee_recipient_ata = market.fee_recipient_ata;
    open_yes_no_market(&mut market, event_id, "Derby winner");
    place_bet(&mut market, &alice, &alice_ata, event_id, 0, 100);
    place_bet(&mut market, &carol, &carol_ata, event_id, 1, 300);
    settle(&mut market, event_id, 0);
    send_transaction_from_instructions(
        &mut market.svm,
        vec![claim_winnings_ix(
            mint,
            &alice.pubkey(),
            &alice_ata,
            event_id,
            0,
        )],
        &[&alice],
        &alice.pubkey(),
        None,
    )
    .unwrap();
    send_transaction_from_instructions(
        &mut market.svm,
        vec![close_losing_bet_ix(&carol.pubkey(), event_id, 1)],
        &[&carol],
        &carol.pubkey(),
        None,
    )
    .unwrap();

    // Every bet is closed, so only the signer stands between Mallory and the
    // rent.
    let mallory = create_wallet(&mut market.svm, 10_000_000_000).unwrap();
    let outcome_close = send_transaction_from_instructions(
        &mut market.svm,
        vec![close_outcome_ix(mallory.pubkey(), event_id, 0)],
        &[&mallory],
        &mallory.pubkey(),
        None,
    );
    assert_fails_with(outcome_close, BettingError::Unauthorized);
    let event_close = send_transaction_from_instructions(
        &mut market.svm,
        vec![close_event_ix(
            mallory.pubkey(),
            mint,
            fee_recipient,
            fee_recipient_ata,
            event_id,
        )],
        &[&mallory],
        &mallory.pubkey(),
        None,
    );
    assert_fails_with(event_close, BettingError::Unauthorized);
    let event = event_pda(event_id);
    assert!(account_is_open(&market, &event));
    assert!(account_is_open(&market, &outcome_pda(&event, 0)));

    close_outcomes_and_event(&mut market, event_id, 2);
}

// The event's vault is the event PDA's associated token account, and the
// event PDA comes only from the event id, so anyone can work it out for any
// future event. Mallory creates the vault for event 7 before the admin opens
// it, paying its rent herself. The admin can still open event 7.
#[test]
fn test_initialize_event_when_vault_already_exists() {
    let mut market = setup();
    let event_id: u64 = 7;
    init_config(&mut market);

    let mallory = create_wallet(&mut market.svm, 1_000_000_000).unwrap();
    let event = event_pda(event_id);
    let mint = market.mint;
    let vault =
        create_associated_token_account(&mut market.svm, &event, &mint, &mallory, None).unwrap();

    let admin = market.admin.pubkey();
    send_transaction_from_instructions(
        &mut market.svm,
        vec![initialize_event_ix(
            admin,
            mint,
            event_id,
            "Will it rain tomorrow?",
        )],
        &[&market.admin],
        &admin,
        None,
    )
    .unwrap();

    assert_eq!(read_event(&market, event_id).event_id, event_id);
    assert_eq!(get_token_account_balance(&market.svm, &vault).unwrap(), 0);
}
