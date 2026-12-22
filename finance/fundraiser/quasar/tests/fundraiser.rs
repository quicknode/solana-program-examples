//! quasar-test integration tests: create a fundraiser, contribute inside the
//! window, refund after a failed raise, pay the maker after a successful one,
//! close every contribution account and then the fundraiser, and raise again
//! at the same address, plus the deadline, target, claim, and
//! account-binding guard rails.

use {
    quasar_fundraiser::{
        ContributeArgs, Contribution, Fundraiser, FundraiserError, ID, InitializeFundraiserArgs,
        MIN_AMOUNT_TO_RAISE, SECONDS_PER_DAY,
    },
    quasar_lang::{
        Address, ProgramError,
        client::Instruction,
        error::Error,
        sysvar::{Rent, SysvarData},
        wrapper::ProgramId,
    },
    quasar_spl::token::{self, Token},
    quasar_test::{Outcome, Test},
    solana_program_option::COption,
    solana_program_pack::Pack,
    spl_token_interface::state::{Account as TokenAccount, AccountState, Mint},
};

/// Decimals of the raised token. Two keeps one major unit at 100 minor units,
/// below every contribution the tests make.
const MINT_DECIMALS: u8 = 2;
/// One major unit of the raised token, the smallest contribution allowed.
const ONE_TOKEN: u64 = 10_u64.pow(MINT_DECIMALS as u32);
/// Fundraising target in minor units of the raised token.
const TARGET_AMOUNT: u64 = 10_000;
/// Fundraising window length in days.
const DURATION_DAYS: u16 = 30;
/// Arbitrary fixed unix timestamp the clock is set to before initialize, so
/// deadline math in tests is deterministic.
const START_TIME: i64 = 1_750_000_000;
/// First timestamp at which the fundraising window is closed.
const DEADLINE: i64 = START_TIME + DURATION_DAYS as i64 * SECONDS_PER_DAY;
/// Token balance each contributor's token account starts with.
const CONTRIBUTOR_STARTING_BALANCE: u64 = 100_000;
/// A contribution below the target, used by the refund-path tests.
const PARTIAL_CONTRIBUTION: u64 = 500;
/// A second, different contribution below the target.
const SECOND_PARTIAL_CONTRIBUTION: u64 = 1_300;
/// Three unequal contributions that sum to exactly the target.
const CONTRIBUTIONS_REACHING_TARGET: [u64; 3] = [4_700, 3_100, 2_200];
/// Tokens sent straight to the vault, outside `contribute`.
const DONATION: u64 = 750;
/// A wallet's starting balance, 10 SOL.
const WALLET_LAMPORTS: u64 = 10_000_000_000;

// Deterministic addresses.
const SYSTEM: Address = Address::new_from_array([0; 32]);
const MAKER: Address = Address::new_from_array([1; 32]);
const MINT: Address = Address::new_from_array([2; 32]);
const VAULT: Address = Address::new_from_array([3; 32]);
const CONTRIBUTOR: Address = Address::new_from_array([4; 32]);
const CONTRIBUTOR_TA: Address = Address::new_from_array([5; 32]);
const MAKER_TA: Address = Address::new_from_array([6; 32]);
const ATTACKER: Address = Address::new_from_array([7; 32]);
const ATTACKER_TA: Address = Address::new_from_array([8; 32]);
const DECOY_VAULT: Address = Address::new_from_array([9; 32]);

/// A contributor's wallet and their token account in the raised mint.
#[derive(Clone, Copy)]
struct ContributorKeys {
    wallet: Address,
    token_account: Address,
}

const FIRST_CONTRIBUTOR: ContributorKeys = ContributorKeys {
    wallet: CONTRIBUTOR,
    token_account: CONTRIBUTOR_TA,
};
const SECOND_CONTRIBUTOR: ContributorKeys = ContributorKeys {
    wallet: Address::new_from_array([10; 32]),
    token_account: Address::new_from_array([11; 32]),
};
const THIRD_CONTRIBUTOR: ContributorKeys = ContributorKeys {
    wallet: Address::new_from_array([12; 32]),
    token_account: Address::new_from_array([13; 32]),
};
/// Arrives after the claim.
const LATE_CONTRIBUTOR: ContributorKeys = ContributorKeys {
    wallet: Address::new_from_array([14; 32]),
    token_account: Address::new_from_array([15; 32]),
};
/// Contributors to a second raise at the same fundraiser address.
const NEXT_RAISE_CONTRIBUTORS: [ContributorKeys; 2] = [
    ContributorKeys {
        wallet: Address::new_from_array([16; 32]),
        token_account: Address::new_from_array([17; 32]),
    },
    ContributorKeys {
        wallet: Address::new_from_array([18; 32]),
        token_account: Address::new_from_array([19; 32]),
    },
];
/// The contributors whose `CONTRIBUTIONS_REACHING_TARGET` fund a raise.
const TARGET_CONTRIBUTORS: [ContributorKeys; 3] =
    [FIRST_CONTRIBUTOR, SECOND_CONTRIBUTOR, THIRD_CONTRIBUTOR];

fn fundraiser_address() -> (Address, u8) {
    Address::find_program_address(&[b"fundraiser", MAKER.as_ref()], &ID)
}

fn contribution_address(fundraiser: &Address, contributor: &Address) -> (Address, u8) {
    Address::find_program_address(
        &[b"contribution", fundraiser.as_ref(), contributor.as_ref()],
        &ID,
    )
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

/// An account an instruction will create: every account an instruction names
/// must exist in the test, so it starts as an empty system account. Leaves an
/// account that already exists as it is.
fn add_empty(test: &mut Test, key: Address) {
    if !exists(test, key) {
        test.set(key, SYSTEM, 0, vec![]);
    }
}

/// Whether the test knows the account at all, closed or not.
fn known(test: &Test, key: Address) -> bool {
    test.state().iter().any(|(known, ..)| *known == key)
}

/// Whether the account exists onchain: it holds lamports.
fn exists(test: &Test, key: Address) -> bool {
    known(test, key) && test.lamports(&key) > 0
}

fn tokens(test: &Test, key: Address) -> u64 {
    TokenAccount::unpack(test.data(&key))
        .expect("a token account")
        .amount
}

fn assert_tokens(test: &Test, key: Address, expected: u64) {
    assert_eq!(
        tokens(test, key),
        expected,
        "unexpected token balance for {key}"
    );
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

/// Load classic SPL Token, register the maker, the maker's token account and
/// the mint, and set the clock to the fixed start time.
fn base_world(test: &mut Test) {
    test.add_elf(Token::ID, Test::spl_token_elf());
    add_wallet(test, MAKER);
    add_mint(test, MINT, MAKER, 1_000_000_000, MINT_DECIMALS);
    add_token_account(test, MAKER_TA, MINT, MAKER, 0);
    warp_to_timestamp(test, START_TIME);
}

fn initialize_fundraiser(test: &mut Test, amount_to_raise: u64, duration: u16) -> Outcome {
    let (fundraiser, _) = fundraiser_address();
    add_empty(test, fundraiser);
    add_empty(test, VAULT);
    test.run(quasar_fundraiser::initialize_fundraiser::instruction(
        (MAKER, MINT, fundraiser, VAULT, Rent::ID, Token::ID, SYSTEM),
        InitializeFundraiserArgs {
            amount_to_raise,
            duration,
        },
    ))
}

/// Give a contributor a wallet and a funded token account.
fn add_contributor(test: &mut Test, contributor: ContributorKeys) {
    add_wallet(test, contributor.wallet);
    add_token_account(
        test,
        contributor.token_account,
        MINT,
        contributor.wallet,
        CONTRIBUTOR_STARTING_BALANCE,
    );
}

/// A world with an initialized fundraiser and a funded contributor.
fn initialized_world(test: &mut Test) -> Address {
    base_world(test);
    initialize_fundraiser(test, TARGET_AMOUNT, DURATION_DAYS).succeeds();
    add_contributor(test, FIRST_CONTRIBUTOR);
    fundraiser_address().0
}

fn contribution(_test: &Test, fundraiser: Address, contributor: ContributorKeys) -> Address {
    contribution_address(&fundraiser, &contributor.wallet).0
}

fn contribute_instruction(
    test: &mut Test,
    contributor: ContributorKeys,
    amount: u64,
) -> Instruction {
    let (fundraiser, _) = fundraiser_address();
    let contribution = contribution_address(&fundraiser, &contributor.wallet).0;
    add_empty(test, contribution);
    quasar_fundraiser::contribute::instruction(
        (
            contributor.wallet,
            MAKER,
            fundraiser,
            contribution,
            contributor.token_account,
            VAULT,
            MINT,
            Token::ID,
            SYSTEM,
        ),
        ContributeArgs { amount },
    )
}

fn contribute_from(test: &mut Test, contributor: ContributorKeys, amount: u64) -> Outcome {
    let instruction = contribute_instruction(test, contributor, amount);
    test.run(instruction)
}

fn contribute(test: &mut Test, amount: u64) -> Outcome {
    contribute_from(test, FIRST_CONTRIBUTOR, amount)
}

/// Three contributors whose contributions reach the target exactly.
fn fund_to_target(test: &mut Test) {
    for (contributor, amount) in TARGET_CONTRIBUTORS
        .iter()
        .zip(CONTRIBUTIONS_REACHING_TARGET)
    {
        if contributor.wallet != CONTRIBUTOR {
            add_contributor(test, *contributor);
        }
        contribute_from(test, *contributor, amount).succeeds();
    }
}

fn refund_instruction(contributor: ContributorKeys) -> Instruction {
    let (fundraiser, _) = fundraiser_address();
    quasar_fundraiser::refund::instruction(
        (
            contributor.wallet,
            MAKER,
            fundraiser,
            contribution_address(&fundraiser, &contributor.wallet).0,
            contributor.token_account,
            VAULT,
            MINT,
            Token::ID,
        ),
        (),
    )
}

fn refund_for(test: &mut Test, contributor: ContributorKeys) -> Outcome {
    test.run(refund_instruction(contributor))
}

fn refund(test: &mut Test) -> Outcome {
    refund_for(test, FIRST_CONTRIBUTOR)
}

fn check_contributions(test: &mut Test) -> Outcome {
    test.run(quasar_fundraiser::check_contributions::instruction(
        (
            MAKER,
            fundraiser_address().0,
            VAULT,
            MAKER_TA,
            MINT,
            Token::ID,
        ),
        (),
    ))
}

fn close_contribution_instruction(
    contributor: ContributorKeys,
    fundraiser: Address,
) -> Instruction {
    quasar_fundraiser::close_contribution::instruction(
        (
            contributor.wallet,
            fundraiser,
            contribution_address(&fundraiser, &contributor.wallet).0,
        ),
        (),
    )
}

fn close_contribution_for(
    test: &mut Test,
    contributor: ContributorKeys,
    fundraiser: Address,
) -> Outcome {
    test.run(close_contribution_instruction(contributor, fundraiser))
}

fn close_contribution(test: &mut Test, fundraiser: Address) -> Outcome {
    close_contribution_for(test, FIRST_CONTRIBUTOR, fundraiser)
}

fn close_fundraiser(test: &mut Test) -> Outcome {
    test.run(quasar_fundraiser::close_fundraiser::instruction(
        (
            MAKER,
            fundraiser_address().0,
            VAULT,
            MAKER_TA,
            MINT,
            Token::ID,
        ),
        (),
    ))
}

/// Send tokens straight to the vault, bypassing `contribute`, by rewriting
/// the vault's balance.
fn donate_to_vault(test: &mut Test, fundraiser: Address, amount: u64) {
    let balance = tokens(test, VAULT);
    add_token_account(test, VAULT, MINT, fundraiser, balance + amount);
}

fn open_contributions(test: &Test, fundraiser: Address) -> u32 {
    test.read::<Fundraiser>(&fundraiser).open_contributions
}

fn is_claimed(test: &Test, fundraiser: Address) -> bool {
    test.read::<Fundraiser>(&fundraiser).claimed
}

#[test]
fn initialize_records_state_and_clock_time() {
    let test = &mut Test::new(ID, "quasar_fundraiser");
    base_world(test);
    initialize_fundraiser(test, TARGET_AMOUNT, DURATION_DAYS).succeeds();
    assert_tokens(test, VAULT, 0);

    let (fundraiser, expected_bump) = fundraiser_address();
    let state = test.read::<Fundraiser>(&fundraiser);
    assert_eq!(state.maker, MAKER);
    assert_eq!(state.mint_to_raise, MINT);
    assert_eq!(state.vault, VAULT);
    assert_eq!(state.amount_to_raise, TARGET_AMOUNT);
    assert_eq!(state.current_amount, 0);
    assert_eq!(state.time_started, START_TIME);
    assert_eq!(state.duration, DURATION_DAYS);
    assert!(!state.claimed);
    assert_eq!(state.open_contributions, 0);
    assert_eq!(state.bump, expected_bump);
}

#[test]
fn initialize_rejects_zero_amount() {
    let test = &mut Test::new(ID, "quasar_fundraiser");
    base_world(test);
    initialize_fundraiser(test, 0, DURATION_DAYS).fails(FundraiserError::InvalidAmount);
}

/// The target must be at least `MIN_AMOUNT_TO_RAISE` major units; one minor
/// unit less is refused and the minimum itself is accepted.
#[test]
fn initialize_rejects_target_below_minimum() {
    let test = &mut Test::new(ID, "quasar_fundraiser");
    base_world(test);
    let minimum = MIN_AMOUNT_TO_RAISE * ONE_TOKEN;
    initialize_fundraiser(test, minimum - 1, DURATION_DAYS).fails(FundraiserError::InvalidAmount);
    initialize_fundraiser(test, minimum, DURATION_DAYS).succeeds();
}

#[test]
fn initialize_rejects_zero_duration() {
    let test = &mut Test::new(ID, "quasar_fundraiser");
    base_world(test);
    initialize_fundraiser(test, TARGET_AMOUNT, 0).fails(FundraiserError::InvalidDuration);
}

#[test]
fn contribute_creates_contribution_and_moves_tokens() {
    let test = &mut Test::new(ID, "quasar_fundraiser");
    let fundraiser = initialized_world(test);

    contribute(test, PARTIAL_CONTRIBUTION).succeeds();
    assert_tokens(test, VAULT, PARTIAL_CONTRIBUTION);
    assert_tokens(
        test,
        CONTRIBUTOR_TA,
        CONTRIBUTOR_STARTING_BALANCE - PARTIAL_CONTRIBUTION,
    );

    let fundraiser_state = test.read::<Fundraiser>(&fundraiser);
    assert_eq!(fundraiser_state.current_amount, PARTIAL_CONTRIBUTION);
    assert_eq!(fundraiser_state.open_contributions, 1);

    let (contribution, expected_bump) = contribution_address(&fundraiser, &CONTRIBUTOR);
    let contribution_state = test.read::<Contribution>(&contribution);
    assert_eq!(contribution_state.amount, PARTIAL_CONTRIBUTION);
    assert_eq!(contribution_state.bump, expected_bump);
}

/// A contribution must be at least one major unit of the raised token. One
/// minor unit less, and zero, are refused with nothing moved and no
/// contribution account opened; exactly one major unit is accepted.
#[test]
fn contribute_below_one_major_unit_fails() {
    let test = &mut Test::new(ID, "quasar_fundraiser");
    let fundraiser = initialized_world(test);

    for amount in [ONE_TOKEN - 1, 0] {
        contribute(test, amount).fails(FundraiserError::ContributionTooSmall);
    }
    assert_eq!(tokens(test, VAULT), 0);
    assert_eq!(open_contributions(test, fundraiser), 0);

    contribute(test, ONE_TOKEN).succeeds();
    assert_tokens(test, VAULT, ONE_TOKEN);
}

#[test]
fn contributions_accumulate_in_one_contribution() {
    let test = &mut Test::new(ID, "quasar_fundraiser");
    let fundraiser = initialized_world(test);
    contribute(test, PARTIAL_CONTRIBUTION).succeeds();

    // The second contribution reuses the contribution account created by the
    // first, so the fundraiser still counts one open contribution account.
    let expected_total = PARTIAL_CONTRIBUTION + SECOND_PARTIAL_CONTRIBUTION;
    contribute(test, SECOND_PARTIAL_CONTRIBUTION).succeeds();
    assert_tokens(test, VAULT, expected_total);

    let contribution = contribution(test, fundraiser, FIRST_CONTRIBUTOR);
    assert_eq!(
        test.read::<Contribution>(&contribution).amount,
        expected_total
    );
    assert_eq!(
        test.read::<Fundraiser>(&fundraiser).current_amount,
        expected_total
    );
    assert_eq!(open_contributions(test, fundraiser), 1);
}

#[test]
fn contribute_rejected_after_deadline() {
    let test = &mut Test::new(ID, "quasar_fundraiser");
    initialized_world(test);
    warp_to_timestamp(test, DEADLINE);
    contribute(test, PARTIAL_CONTRIBUTION).fails(FundraiserError::FundraiserEnded);
}

#[test]
fn contribute_allowed_just_before_deadline() {
    let test = &mut Test::new(ID, "quasar_fundraiser");
    initialized_world(test);
    warp_to_timestamp(test, DEADLINE - 1);
    contribute(test, PARTIAL_CONTRIBUTION).succeeds();
    assert_tokens(test, VAULT, PARTIAL_CONTRIBUTION);
}

#[test]
fn contribute_rejects_vault_not_bound_to_fundraiser() {
    let test = &mut Test::new(ID, "quasar_fundraiser");
    let fundraiser = initialized_world(test);

    // The attacker tries to credit the fundraiser while depositing into a
    // decoy token account instead of the fundraiser's stored vault.
    add_token_account(test, DECOY_VAULT, MINT, fundraiser, 0);

    let mut instruction = contribute_instruction(test, FIRST_CONTRIBUTOR, PARTIAL_CONTRIBUTION);
    // Account index 5 is the vault (accounts-struct field order).
    instruction.accounts[5].pubkey = DECOY_VAULT;

    test.run(instruction).fails(Error::HasOne);
}

#[test]
fn contribute_after_claim_fails() {
    let test = &mut Test::new(ID, "quasar_fundraiser");
    let fundraiser = initialized_world(test);
    fund_to_target(test);
    check_contributions(test).succeeds();

    // The deadline is still days away, but the vault has been paid out.
    warp_to_timestamp(test, START_TIME + SECONDS_PER_DAY);
    add_contributor(test, LATE_CONTRIBUTOR);
    contribute_from(test, LATE_CONTRIBUTOR, PARTIAL_CONTRIBUTION)
        .fails(FundraiserError::FundraiserClaimed);

    assert_eq!(
        tokens(test, LATE_CONTRIBUTOR.token_account),
        CONTRIBUTOR_STARTING_BALANCE
    );
    assert_eq!(
        open_contributions(test, fundraiser),
        TARGET_CONTRIBUTORS.len() as u32
    );
}

#[test]
fn refund_returns_tokens_after_failed_fundraiser() {
    let test = &mut Test::new(ID, "quasar_fundraiser");
    let fundraiser = initialized_world(test);
    contribute(test, PARTIAL_CONTRIBUTION).succeeds();

    warp_to_timestamp(test, DEADLINE);

    let contribution = contribution(test, fundraiser, FIRST_CONTRIBUTOR);
    refund(test).succeeds();
    assert_tokens(test, VAULT, 0);
    assert_tokens(test, CONTRIBUTOR_TA, CONTRIBUTOR_STARTING_BALANCE);
    // The contribution account was closed and its rent returned.
    assert_closed(test, contribution);

    let fundraiser_state = test.read::<Fundraiser>(&fundraiser);
    assert_eq!(fundraiser_state.current_amount, 0);
    assert_eq!(fundraiser_state.open_contributions, 0);
}

#[test]
fn anyone_can_refund_a_contributor() {
    let test = &mut Test::new(ID, "quasar_fundraiser");
    let fundraiser = initialized_world(test);
    contribute(test, SECOND_PARTIAL_CONTRIBUTION).succeeds();
    warp_to_timestamp(test, DEADLINE);

    // No account in the refund is a signer: whoever sends it, the tokens
    // and the rent go to the contributor, who signs nothing.
    let instruction = refund_instruction(FIRST_CONTRIBUTOR);
    assert!(
        instruction.accounts.iter().all(|meta| !meta.is_signer),
        "refund must not require any signature"
    );

    let contribution = contribution(test, fundraiser, FIRST_CONTRIBUTOR);
    let rent = test.lamports(&contribution);
    let contributor_lamports_before = test.lamports(&CONTRIBUTOR);

    test.run(instruction).succeeds();
    assert_tokens(test, CONTRIBUTOR_TA, CONTRIBUTOR_STARTING_BALANCE);
    assert_closed(test, contribution);
    assert_eq!(
        test.lamports(&CONTRIBUTOR),
        contributor_lamports_before + rent
    );
}

#[test]
fn refund_rejected_before_deadline() {
    let test = &mut Test::new(ID, "quasar_fundraiser");
    initialized_world(test);
    contribute(test, PARTIAL_CONTRIBUTION).succeeds();

    warp_to_timestamp(test, DEADLINE - 1);
    refund(test).fails(FundraiserError::FundraiserNotEnded);
}

#[test]
fn refund_rejected_when_target_met() {
    let test = &mut Test::new(ID, "quasar_fundraiser");
    initialized_world(test);
    fund_to_target(test);

    warp_to_timestamp(test, DEADLINE);
    refund(test).fails(FundraiserError::TargetMet);
    assert_eq!(tokens(test, VAULT), TARGET_AMOUNT);
}

#[test]
fn refund_rejects_another_contributors_account() {
    let test = &mut Test::new(ID, "quasar_fundraiser");
    initialized_world(test);
    contribute(test, PARTIAL_CONTRIBUTION).succeeds();

    warp_to_timestamp(test, DEADLINE);

    add_wallet(test, ATTACKER);
    add_token_account(test, ATTACKER_TA, MINT, ATTACKER, 0);

    // Refunds need no signature, so the attacker names the victim as the
    // contributor but routes the tokens to their own token account. The
    // destination must be owned by the contributor.
    let mut instruction = refund_instruction(FIRST_CONTRIBUTOR);
    // Account indices follow the accounts-struct field order:
    // 0 contributor, 3 contribution, 4 contributor_ta.
    instruction.accounts[4].pubkey = ATTACKER_TA;
    // `token(authority = contributor)` refuses it with `token::Error::Authority`.
    test.run(instruction).fails(token::Error::Authority);

    // The attacker names themselves as the contributor, with their own token
    // account, against the victim's contributor record. The record's PDA is
    // derived from ["contribution", fundraiser, attacker], which does not
    // match.
    let mut instruction = refund_instruction(FIRST_CONTRIBUTOR);
    instruction.accounts[0].pubkey = ATTACKER;
    instruction.accounts[4].pubkey = ATTACKER_TA;
    test.run(instruction).fails(ProgramError::InvalidSeeds);

    // The vault still holds the victim's contribution.
    assert_eq!(tokens(test, VAULT), PARTIAL_CONTRIBUTION);
    assert_eq!(tokens(test, ATTACKER_TA), 0);
}

#[test]
fn check_contributions_pays_maker_and_marks_claimed() {
    let test = &mut Test::new(ID, "quasar_fundraiser");
    let fundraiser = initialized_world(test);
    fund_to_target(test);

    check_contributions(test).succeeds();
    assert_tokens(test, MAKER_TA, TARGET_AMOUNT);
    assert_tokens(test, VAULT, 0);

    // The fundraiser and the vault stay open, the fundraiser marked claimed,
    // until every contribution account written for it is closed.
    assert!(exists(test, VAULT), "the vault survives the claim");
    assert!(is_claimed(test, fundraiser));
    assert_eq!(
        open_contributions(test, fundraiser),
        TARGET_CONTRIBUTORS.len() as u32
    );
}

#[test]
fn check_contributions_rejected_below_target() {
    let test = &mut Test::new(ID, "quasar_fundraiser");
    initialized_world(test);
    contribute(test, PARTIAL_CONTRIBUTION).succeeds();

    check_contributions(test).fails(FundraiserError::TargetNotMet);
}

#[test]
fn check_contributions_ignores_direct_vault_donations() {
    let test = &mut Test::new(ID, "quasar_fundraiser");
    let fundraiser = initialized_world(test);

    // The full target sent straight to the vault leaves the state-tracked
    // current_amount at 0, so the claim must fail.
    donate_to_vault(test, fundraiser, TARGET_AMOUNT);

    check_contributions(test).fails(FundraiserError::TargetNotMet);
    assert!(!is_claimed(test, fundraiser));
}

#[test]
fn second_claim_fails() {
    let test = &mut Test::new(ID, "quasar_fundraiser");
    let fundraiser = initialized_world(test);
    fund_to_target(test);
    check_contributions(test).succeeds();

    // A donation to the vault after the claim must not make a second claim
    // possible.
    donate_to_vault(test, fundraiser, DONATION);

    check_contributions(test).fails(FundraiserError::FundraiserClaimed);
    assert_eq!(tokens(test, MAKER_TA), TARGET_AMOUNT);
    assert_eq!(tokens(test, VAULT), DONATION);
}

#[test]
fn close_contribution_returns_rent_after_successful_raise() {
    let test = &mut Test::new(ID, "quasar_fundraiser");
    let fundraiser = initialized_world(test);
    fund_to_target(test);
    check_contributions(test).succeeds();

    // The claim leaves the contribution account open with its rent inside.
    let contribution = contribution(test, fundraiser, FIRST_CONTRIBUTOR);
    let rent = test.lamports(&contribution);
    assert!(rent > 0, "the contribution account survives the claim");
    let lamports_before = test.lamports(&CONTRIBUTOR);

    close_contribution(test, fundraiser).succeeds();
    assert_closed(test, contribution);
    assert_eq!(
        test.lamports(&CONTRIBUTOR),
        lamports_before + rent,
        "the contribution account's rent returns to the contributor"
    );
    assert_eq!(
        open_contributions(test, fundraiser),
        TARGET_CONTRIBUTORS.len() as u32 - 1
    );
}

#[test]
fn anyone_can_close_contribution_accounts_after_claim() {
    let test = &mut Test::new(ID, "quasar_fundraiser");
    let fundraiser = initialized_world(test);
    fund_to_target(test);
    check_contributions(test).succeeds();

    // Whoever sends it, each rent deposit goes to its contributor, who signs
    // nothing.
    for contributor in TARGET_CONTRIBUTORS {
        let instruction = close_contribution_instruction(contributor, fundraiser);
        assert!(
            instruction.accounts.iter().all(|meta| !meta.is_signer),
            "close_contribution must not require any signature"
        );

        let contribution = contribution(test, fundraiser, contributor);
        let rent = test.lamports(&contribution);
        let lamports_before = test.lamports(&contributor.wallet);
        test.run(instruction).succeeds();
        assert_closed(test, contribution);
        assert_eq!(test.lamports(&contributor.wallet), lamports_before + rent);
    }

    assert_eq!(open_contributions(test, fundraiser), 0);
}

#[test]
fn close_contribution_before_claim_fails() {
    let test = &mut Test::new(ID, "quasar_fundraiser");
    let fundraiser = initialized_world(test);
    contribute(test, PARTIAL_CONTRIBUTION).succeeds();

    // The fundraiser is unclaimed, so the contribution can still be
    // refunded: closing the record now would erase what the vault owes.
    close_contribution(test, fundraiser).fails(FundraiserError::FundraiserNotClaimed);

    let contribution = contribution(test, fundraiser, FIRST_CONTRIBUTOR);
    assert_eq!(
        test.read::<Contribution>(&contribution).amount,
        PARTIAL_CONTRIBUTION
    );
    assert_eq!(open_contributions(test, fundraiser), 1);
}

#[test]
fn close_fundraiser_after_failed_raise_allows_a_new_raise() {
    let test = &mut Test::new(ID, "quasar_fundraiser");
    let fundraiser = initialized_world(test);
    contribute(test, PARTIAL_CONTRIBUTION).succeeds();

    // The raise fails; the contributor takes their refund.
    warp_to_timestamp(test, DEADLINE);
    refund(test).succeeds();

    close_fundraiser(test).succeeds();
    assert_closed(test, VAULT);
    assert_closed(test, fundraiser);

    // The same maker can now open a fresh fundraiser at the same address.
    initialize_fundraiser(test, TARGET_AMOUNT, DURATION_DAYS).succeeds();
    let state = test.read::<Fundraiser>(&fundraiser);
    assert_eq!(state.current_amount, 0);
    assert_eq!(state.amount_to_raise, TARGET_AMOUNT);
    assert_eq!(state.time_started, DEADLINE);
    assert_eq!(tokens(test, VAULT), 0);
}

#[test]
fn close_fundraiser_after_claim_allows_a_new_raise() {
    let test = &mut Test::new(ID, "quasar_fundraiser");
    let fundraiser = initialized_world(test);
    fund_to_target(test);
    check_contributions(test).succeeds();

    for contributor in TARGET_CONTRIBUTORS {
        close_contribution_for(test, contributor, fundraiser).succeeds();
    }
    // A claimed fundraiser closes without waiting for its deadline.
    close_fundraiser(test).succeeds();
    assert_closed(test, VAULT);
    assert_closed(test, fundraiser);

    initialize_fundraiser(test, TARGET_AMOUNT, DURATION_DAYS).succeeds();
    assert!(!is_claimed(test, fundraiser));
    assert_eq!(test.read::<Fundraiser>(&fundraiser).current_amount, 0);
}

#[test]
fn close_fundraiser_before_deadline_fails() {
    let test = &mut Test::new(ID, "quasar_fundraiser");
    let fundraiser = initialized_world(test);

    // One second short of the deadline.
    warp_to_timestamp(test, DEADLINE - 1);

    close_fundraiser(test).fails(FundraiserError::FundraiserNotEnded);
    assert!(exists(test, fundraiser));
}

#[test]
fn close_fundraiser_with_unrefunded_contributions_fails() {
    let test = &mut Test::new(ID, "quasar_fundraiser");
    initialized_world(test);
    contribute(test, PARTIAL_CONTRIBUTION).succeeds();

    // Past the deadline but the contribution has not been refunded, so
    // closing would strand it in the vault.
    warp_to_timestamp(test, DEADLINE);

    close_fundraiser(test).fails(FundraiserError::RefundsOutstanding);
    assert_eq!(tokens(test, VAULT), PARTIAL_CONTRIBUTION);
}

#[test]
fn close_fundraiser_when_target_met_but_unclaimed_fails() {
    let test = &mut Test::new(ID, "quasar_fundraiser");
    initialized_world(test);
    fund_to_target(test);

    warp_to_timestamp(test, DEADLINE);

    // A raise that met its target closes only after the maker claims it.
    close_fundraiser(test).fails(FundraiserError::TargetMet);
    assert_eq!(tokens(test, VAULT), TARGET_AMOUNT);
}

#[test]
fn close_fundraiser_with_open_contributions_fails() {
    let test = &mut Test::new(ID, "quasar_fundraiser");
    let fundraiser = initialized_world(test);
    fund_to_target(test);
    check_contributions(test).succeeds();

    // Close all but the first contribution account.
    for contributor in &TARGET_CONTRIBUTORS[1..] {
        close_contribution_for(test, *contributor, fundraiser).succeeds();
    }

    close_fundraiser(test).fails(FundraiserError::ContributionsOpen);
    assert!(exists(test, fundraiser));
    assert_eq!(open_contributions(test, fundraiser), 1);
}

#[test]
fn reinitialize_with_open_contributions_fails() {
    let test = &mut Test::new(ID, "quasar_fundraiser");
    let fundraiser = initialized_world(test);
    fund_to_target(test);
    check_contributions(test).succeeds();

    // The claimed fundraiser account still exists, so a new fundraiser
    // cannot be initialized at its address: the System Program refuses to
    // create it with `AccountAlreadyInUse` (`Custom(0)`).
    initialize_fundraiser(test, TARGET_AMOUNT, DURATION_DAYS).fails(ProgramError::Custom(0));
    assert!(is_claimed(test, fundraiser));
    assert_eq!(
        open_contributions(test, fundraiser),
        TARGET_CONTRIBUTORS.len() as u32
    );
}

#[test]
fn stale_contribution_cannot_refund_from_next_raise() {
    let test = &mut Test::new(ID, "quasar_fundraiser");
    let fundraiser = initialized_world(test);

    // Raise one succeeds and the maker claims it.
    fund_to_target(test);
    check_contributions(test).succeeds();

    // The maker closes every contribution account from raise one, then the
    // fundraiser, and starts raise two at the same address.
    for contributor in TARGET_CONTRIBUTORS {
        close_contribution_for(test, contributor, fundraiser).succeeds();
    }
    close_fundraiser(test).succeeds();
    initialize_fundraiser(test, TARGET_AMOUNT, DURATION_DAYS).succeeds();

    // Raise two collects less than the target and fails.
    let next_raise_amounts = [PARTIAL_CONTRIBUTION, SECOND_PARTIAL_CONTRIBUTION];
    for (contributor, amount) in NEXT_RAISE_CONTRIBUTORS.iter().zip(next_raise_amounts) {
        add_contributor(test, *contributor);
        contribute_from(test, *contributor, amount).succeeds();
    }
    let raise_two_total = PARTIAL_CONTRIBUTION + SECOND_PARTIAL_CONTRIBUTION;
    assert_eq!(open_contributions(test, fundraiser), 2);
    warp_to_timestamp(test, DEADLINE);

    // A raise-one contributor tries to take a refund from raise two. Their
    // contribution account was closed with raise one, so the address is a
    // system-owned empty account, not a contributor record: there is nothing
    // to refund.
    let stale_contributor = FIRST_CONTRIBUTOR;
    let stale_balance = tokens(test, stale_contributor.token_account);
    let stale_contribution = contribution(test, fundraiser, stale_contributor);
    assert_eq!(test.owner(&stale_contribution), SYSTEM);
    // Quasar 0.2.0 checks an account's length before its owner, so the empty
    // account fails to load as a `Contribution` with `DataLength`.
    refund_for(test, stale_contributor).fails(Error::DataLength);
    assert_eq!(tokens(test, VAULT), raise_two_total);
    assert_eq!(tokens(test, stale_contributor.token_account), stale_balance);

    // Every raise-two contributor is refunded in full.
    for contributor in NEXT_RAISE_CONTRIBUTORS {
        refund_for(test, contributor).succeeds();
        assert_tokens(
            test,
            contributor.token_account,
            CONTRIBUTOR_STARTING_BALANCE,
        );
    }
    let state = test.read::<Fundraiser>(&fundraiser);
    assert_eq!(state.current_amount, 0);
    assert_eq!(state.open_contributions, 0);
    assert_eq!(tokens(test, VAULT), 0);
}

#[test]
fn close_fundraiser_sweeps_direct_donations_to_maker() {
    let test = &mut Test::new(ID, "quasar_fundraiser");
    let fundraiser = initialized_world(test);

    // Tokens sent straight to the vault are outside the program's
    // accounting; on close they go to the maker instead of being burned
    // with the account.
    donate_to_vault(test, fundraiser, DONATION);

    warp_to_timestamp(test, DEADLINE);
    close_fundraiser(test).succeeds();
    assert_tokens(test, MAKER_TA, DONATION);
    assert_closed(test, VAULT);
    assert_closed(test, fundraiser);
}
