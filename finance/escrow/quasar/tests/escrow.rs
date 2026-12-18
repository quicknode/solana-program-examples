//! quasar-test integration tests: make an offer (deposit into the vault),
//! take it (swap the tokens, close the offer and vault back to the maker),
//! cancel it, and reject substituted accounts, non-maker signers, and a take
//! that lands on an offer the maker switched to worse terms.

use {
    quasar_escrow::{EscrowError, ID, MakeOfferArgs, Offer, TakeOfferArgs},
    quasar_lang::{
        Address, ProgramError,
        client::Instruction,
        error::Error,
        sysvar::{Rent, SysvarData},
        wrapper::ProgramId,
    },
    quasar_spl::token::Token,
    quasar_test::{Outcome, Test},
    solana_program_option::COption,
    solana_program_pack::Pack,
    spl_token_interface::state::{Account as TokenAccount, AccountState, Mint},
};

// Deterministic addresses keep tests independent of discovery order.
const SYSTEM: Address = Address::new_from_array([0; 32]);
const MAKER: Address = Address::new_from_array([1; 32]);
const TAKER: Address = Address::new_from_array([2; 32]);
const USDC_MINT: Address = Address::new_from_array([3; 32]);
const TSLAX_MINT: Address = Address::new_from_array([4; 32]);
const MAKER_TOKEN_ACCOUNT_A: Address = Address::new_from_array([5; 32]);
const MAKER_TOKEN_ACCOUNT_B: Address = Address::new_from_array([6; 32]);
const VAULT: Address = Address::new_from_array([7; 32]);
const TAKER_TOKEN_ACCOUNT_A: Address = Address::new_from_array([8; 32]);
const TAKER_TOKEN_ACCOUNT_B: Address = Address::new_from_array([9; 32]);
const ATTACKER: Address = Address::new_from_array([10; 32]);
const ATTACKER_TOKEN_ACCOUNT_A: Address = Address::new_from_array([11; 32]);
const WRONG_MINT: Address = Address::new_from_array([12; 32]);
const WRONG_VAULT: Address = Address::new_from_array([13; 32]);
const TAKER_SECOND_TOKEN_ACCOUNT_B: Address = Address::new_from_array([14; 32]);
const SECOND_VAULT: Address = Address::new_from_array([15; 32]);
const WORTHLESS_MINT: Address = Address::new_from_array([16; 32]);
const TAKER_WORTHLESS_TOKEN_ACCOUNT: Address = Address::new_from_array([17; 32]);

const OFFER_ID: u64 = 7;
const SECOND_OFFER_ID: u64 = 8;

// A wallet's starting balance, 10 SOL.
const WALLET_LAMPORTS: u64 = 10_000_000_000;

// The story the tests tell: the maker (Alice) offers 250 USDC (token A) and
// wants 1 TSLAx (token B) for it, and the taker (Bob) takes the offer. USDC
// has 6 decimals and TSLAx has 8, so every amount below is in those minor
// units.
const USDC_DECIMALS: u8 = 6;
const TSLAX_DECIMALS: u8 = 8;
const ONE_USDC: u64 = 10u64.pow(USDC_DECIMALS as u32);
const ONE_TSLAX: u64 = 10u64.pow(TSLAX_DECIMALS as u32);
const USDC_OFFERED: u64 = 250 * ONE_USDC;
const TSLAX_WANTED: u64 = ONE_TSLAX;
// What each side holds before the offer: both start with the standard
// wallet of 1,000 USDC, and the taker also holds 1 TSLAx. Each mint's supply
// is what its holders were given.
const MAKER_USDC: u64 = 1_000 * ONE_USDC;
const TAKER_USDC: u64 = 1_000 * ONE_USDC;
const TAKER_TSLAX: u64 = ONE_TSLAX;

fn offer_address(maker: &Address, id: u64) -> (Address, u8) {
    Address::find_program_address(&[b"offer", maker.as_ref(), &id.to_le_bytes()], &ID)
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
    if !test.state().iter().any(|(known, ..)| *known == key) {
        test.set(key, SYSTEM, 0, vec![]);
    }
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

/// The program, classic SPL Token, the maker's wallet and both mints: USDC
/// at 6 decimals and TSLAx at 8.
fn base_world() -> Test {
    let mut test = Test::new(ID, "quasar_escrow");
    test.add_elf(Token::ID, Test::spl_token_elf());
    add_wallet(&mut test, MAKER);
    add_mint(
        &mut test,
        USDC_MINT,
        MAKER,
        MAKER_USDC + TAKER_USDC,
        USDC_DECIMALS,
    );
    add_mint(&mut test, TSLAX_MINT, MAKER, TAKER_TSLAX, TSLAX_DECIMALS);
    test
}

/// Register the taker's starting tokens: 1,000 USDC and 1 TSLAx.
fn taker_holding_usdc_and_tslax(test: &mut Test) {
    add_token_account(test, TAKER_TOKEN_ACCOUNT_A, USDC_MINT, TAKER, TAKER_USDC);
    add_token_account(test, TAKER_TOKEN_ACCOUNT_B, TSLAX_MINT, TAKER, TAKER_TSLAX);
}

/// Register a live offer holding `USDC_OFFERED` in the vault, exactly as
/// `make_offer` leaves it.
fn live_offer(test: &mut Test) -> Address {
    let (offer, bump) = offer_address(&MAKER, OFFER_ID);
    test.account_at(
        offer,
        &Offer {
            id: OFFER_ID,
            maker: MAKER,
            token_mint_a: USDC_MINT,
            token_mint_b: TSLAX_MINT,
            maker_token_account_b: MAKER_TOKEN_ACCOUNT_B,
            vault: VAULT,
            receive: TSLAX_WANTED,
            bump,
        },
    );
    add_token_account(test, VAULT, USDC_MINT, offer, USDC_OFFERED);
    offer
}

/// `make_offer` with the given accounts and terms. The offer PDA and the two
/// token accounts it creates are added as empty system accounts if absent.
fn make_offer_instruction(
    test: &mut Test,
    token_mint_b: Address,
    vault: Address,
    id: u64,
    deposit: u64,
    receive: u64,
) -> Instruction {
    let (offer, _) = offer_address(&MAKER, id);
    for created in [offer, MAKER_TOKEN_ACCOUNT_B, vault] {
        add_empty(test, created);
    }
    quasar_escrow::make_offer::instruction(
        (
            MAKER,
            offer,
            USDC_MINT,
            token_mint_b,
            MAKER_TOKEN_ACCOUNT_A,
            MAKER_TOKEN_ACCOUNT_B,
            vault,
            Rent::ID,
            Token::ID,
            SYSTEM,
        ),
        MakeOfferArgs {
            id,
            deposit,
            receive,
        },
    )
}

/// The accounts `take_offer` takes, in field order.
struct Take {
    token_mint_a: Address,
    token_mint_b: Address,
    taker_token_account_b: Address,
    maker_token_account_b: Address,
    vault: Address,
}

const TAKE: Take = Take {
    token_mint_a: USDC_MINT,
    token_mint_b: TSLAX_MINT,
    taker_token_account_b: TAKER_TOKEN_ACCOUNT_B,
    maker_token_account_b: MAKER_TOKEN_ACCOUNT_B,
    vault: VAULT,
};

fn take_offer_with(
    test: &mut Test,
    accounts: Take,
    minimum_token_a_out: u64,
    maximum_token_b_in: u64,
) -> Instruction {
    add_empty(test, TAKER_TOKEN_ACCOUNT_A);
    quasar_escrow::take_offer::instruction(
        (
            TAKER,
            offer_address(&MAKER, OFFER_ID).0,
            MAKER,
            accounts.token_mint_a,
            accounts.token_mint_b,
            TAKER_TOKEN_ACCOUNT_A,
            accounts.taker_token_account_b,
            accounts.maker_token_account_b,
            accounts.vault,
            Rent::ID,
            Token::ID,
            SYSTEM,
        ),
        TakeOfferArgs {
            minimum_token_a_out,
            maximum_token_b_in,
        },
    )
}

/// The taker's `take_offer`, signed for the given terms.
fn take_offer_instruction(
    test: &mut Test,
    minimum_token_a_out: u64,
    maximum_token_b_in: u64,
) -> Instruction {
    take_offer_with(test, TAKE, minimum_token_a_out, maximum_token_b_in)
}

/// `cancel_offer` from `maker`, for `maker`'s own offer `OFFER_ID`.
fn cancel_offer_instruction(
    test: &mut Test,
    maker: Address,
    maker_token_account_a: Address,
) -> Instruction {
    add_empty(test, maker_token_account_a);
    quasar_escrow::cancel_offer::instruction(
        (
            maker,
            offer_address(&maker, OFFER_ID).0,
            USDC_MINT,
            maker_token_account_a,
            VAULT,
            Rent::ID,
            Token::ID,
            SYSTEM,
        ),
        (),
    )
}

#[test]
fn make_offer_records_the_offer_and_funds_the_vault() {
    let mut test = base_world();
    add_token_account(
        &mut test,
        MAKER_TOKEN_ACCOUNT_A,
        USDC_MINT,
        MAKER,
        MAKER_USDC,
    );
    let (offer, bump) = offer_address(&MAKER, OFFER_ID);

    let ix = make_offer_instruction(
        &mut test,
        TSLAX_MINT,
        VAULT,
        OFFER_ID,
        USDC_OFFERED,
        TSLAX_WANTED,
    );
    test.run(ix).succeeds();
    // The deposit landed in the vault.
    assert_tokens(&test, VAULT, USDC_OFFERED);

    // Verify the recorded offer state.
    let state = test.read::<Offer>(&offer);
    assert_eq!(state.id, OFFER_ID, "id");
    assert_eq!(state.maker, MAKER, "maker");
    assert_eq!(state.token_mint_a, USDC_MINT, "token_mint_a");
    assert_eq!(state.token_mint_b, TSLAX_MINT, "token_mint_b");
    assert_eq!(
        state.maker_token_account_b, MAKER_TOKEN_ACCOUNT_B,
        "maker_token_account_b"
    );
    assert_eq!(state.vault, VAULT, "vault");
    assert_eq!(state.receive, TSLAX_WANTED, "receive");
    assert_eq!(state.bump, bump, "bump");
}

#[test]
fn take_offer_swaps_tokens_and_returns_rent_to_the_maker() {
    let mut test = base_world();
    add_wallet(&mut test, TAKER);
    let offer = live_offer(&mut test);
    taker_holding_usdc_and_tslax(&mut test);
    add_token_account(&mut test, MAKER_TOKEN_ACCOUNT_B, TSLAX_MINT, MAKER, 0);

    // Rent destinations are asserted exactly: the maker paid the offer and
    // vault rent in make_offer and must recover both on close.
    let offer_rent = test.lamports(&offer);
    let vault_rent = test.lamports(&VAULT);
    let maker_lamports_before = test.lamports(&MAKER);
    let taker_lamports_before = test.lamports(&TAKER);

    let ix = take_offer_instruction(&mut test, USDC_OFFERED, TSLAX_WANTED);
    test.run(ix).succeeds();
    // Token balances: the taker received the vault's 250 USDC (mint A),
    // ending at 1,250 USDC, and paid the 1 TSLAx (mint B); the maker received
    // the TSLAx.
    assert_tokens(&test, TAKER_TOKEN_ACCOUNT_A, TAKER_USDC + USDC_OFFERED);
    assert_tokens(&test, TAKER_TOKEN_ACCOUNT_B, TAKER_TSLAX - TSLAX_WANTED);
    assert_tokens(&test, MAKER_TOKEN_ACCOUNT_B, TSLAX_WANTED);
    // The offer and vault are closed.
    assert_closed(&test, offer);
    assert_closed(&test, VAULT);

    assert_eq!(
        test.lamports(&MAKER),
        maker_lamports_before + offer_rent + vault_rent,
        "maker must recover the offer and vault rent"
    );
    assert!(
        test.lamports(&TAKER) <= taker_lamports_before,
        "taker must not gain lamports from closing the maker's accounts"
    );
}

#[test]
fn take_offer_rejects_a_mint_that_does_not_match_the_offer() {
    let mut test = base_world();
    add_wallet(&mut test, TAKER);
    live_offer(&mut test);
    taker_holding_usdc_and_tslax(&mut test);
    add_token_account(&mut test, MAKER_TOKEN_ACCOUNT_B, TSLAX_MINT, MAKER, 0);

    // The attacker substitutes a different mint, with USDC's decimals, for
    // token_mint_a. The has_one(token_mint_a) binding to the offer state
    // refuses it.
    add_mint(&mut test, WRONG_MINT, MAKER, MAKER_USDC, USDC_DECIMALS);

    let ix = take_offer_with(
        &mut test,
        Take {
            token_mint_a: WRONG_MINT,
            ..TAKE
        },
        USDC_OFFERED,
        TSLAX_WANTED,
    );
    test.run(ix).fails(Error::HasOne);
}

#[test]
fn take_offer_rejects_a_vault_that_does_not_match_the_offer() {
    let mut test = base_world();
    add_wallet(&mut test, TAKER);
    let offer = live_offer(&mut test);
    taker_holding_usdc_and_tslax(&mut test);
    add_token_account(&mut test, MAKER_TOKEN_ACCOUNT_B, TSLAX_MINT, MAKER, 0);

    // The attacker substitutes a different token account (same mint, also
    // owned by the offer PDA) for the vault. The has_one(vault) binding to
    // the offer state refuses it.
    add_token_account(&mut test, WRONG_VAULT, USDC_MINT, offer, USDC_OFFERED);

    let ix = take_offer_with(
        &mut test,
        Take {
            vault: WRONG_VAULT,
            ..TAKE
        },
        USDC_OFFERED,
        TSLAX_WANTED,
    );
    test.run(ix).fails(Error::HasOne);
}

#[test]
fn cancel_offer_returns_deposit_and_rent_to_the_maker() {
    let mut test = base_world();
    let offer = live_offer(&mut test);
    // Pre-created with a zero balance so the maker's tokens can be compared
    // exactly after the cancel.
    add_token_account(&mut test, MAKER_TOKEN_ACCOUNT_A, USDC_MINT, MAKER, 0);

    let offer_rent = test.lamports(&offer);
    let vault_rent = test.lamports(&VAULT);
    let maker_lamports_before = test.lamports(&MAKER);

    let ix = cancel_offer_instruction(&mut test, MAKER, MAKER_TOKEN_ACCOUNT_A);
    test.run(ix).succeeds();
    // The maker got their mint A tokens back.
    assert_tokens(&test, MAKER_TOKEN_ACCOUNT_A, USDC_OFFERED);
    // The offer and vault are closed.
    assert_closed(&test, offer);
    assert_closed(&test, VAULT);

    assert_eq!(
        test.lamports(&MAKER),
        maker_lamports_before + offer_rent + vault_rent,
        "maker must recover the offer and vault rent"
    );
}

#[test]
fn cancel_offer_rejects_a_signer_who_is_not_the_maker() {
    let mut test = base_world();
    add_wallet(&mut test, ATTACKER);
    let offer = live_offer(&mut test);
    add_token_account(&mut test, ATTACKER_TOKEN_ACCOUNT_A, USDC_MINT, ATTACKER, 0);

    // The attacker signs as the "maker" but passes the real maker's offer.
    // The offer's PDA seeds no longer derive its address with the attacker
    // as maker, so the PDA check refuses it before has_one(maker) runs. The
    // helper names the attacker's own (nonexistent) offer PDA, so the real
    // offer address is substituted at the instruction level.
    let mut ix = cancel_offer_instruction(&mut test, ATTACKER, ATTACKER_TOKEN_ACCOUNT_A);
    // Account order = the accounts-struct field order: maker, offer, ...
    ix.accounts[1].pubkey = offer;

    test.run(ix).fails(ProgramError::InvalidSeeds);
}

/// Send `make_offer` for the given amounts and wanted token, from a maker who
/// holds token A.
fn make_offer(test: &mut Test, deposit: u64, receive: u64, token_mint_b: Address) -> Outcome {
    let ix = make_offer_instruction(test, token_mint_b, VAULT, OFFER_ID, deposit, receive);
    test.run(ix)
}

fn maker_holding_token_a() -> Test {
    let mut test = base_world();
    add_token_account(
        &mut test,
        MAKER_TOKEN_ACCOUNT_A,
        USDC_MINT,
        MAKER,
        MAKER_USDC,
    );
    test
}

#[test]
fn make_offer_rejects_a_zero_deposit() {
    let mut test = maker_holding_token_a();
    make_offer(&mut test, 0, TSLAX_WANTED, TSLAX_MINT).fails(EscrowError::ZeroAmount);
}

#[test]
fn make_offer_rejects_a_zero_receive_amount() {
    let mut test = maker_holding_token_a();
    make_offer(&mut test, USDC_OFFERED, 0, TSLAX_MINT).fails(EscrowError::ZeroAmount);
}

#[test]
fn make_offer_rejects_an_offer_of_a_token_for_itself() {
    let mut test = maker_holding_token_a();
    // Both mint slots hold the same account, and Quasar refuses an account
    // passed twice before the handler runs (`DuplicateAccount`, 3000; Quasar
    // 0.1.0 failed the second load with `AccountBorrowFailed`).
    make_offer(&mut test, USDC_OFFERED, TSLAX_WANTED, USDC_MINT).fails(Error::DuplicateAccount);
}

/// The bait and switch: the maker makes an offer, the taker signs a
/// `take_offer` for its terms, and before the taker's transaction lands the
/// maker cancels and re-makes the same id at the switched terms. The offer is
/// at the same address, so the taker's transaction reaches the new offer; it
/// must fail with `OfferTermsChanged` and leave the taker's tokens where they
/// were.
fn assert_switched_offer_refused(switched_deposit: u64, switched_receive: u64) {
    let mut test = maker_holding_token_a();
    add_wallet(&mut test, TAKER);
    taker_holding_usdc_and_tslax(&mut test);

    make_offer(&mut test, USDC_OFFERED, TSLAX_WANTED, TSLAX_MINT).succeeds();

    // The taker signs for the terms they saw.
    let take = take_offer_instruction(&mut test, USDC_OFFERED, TSLAX_WANTED);

    // The maker switches the offer before the taker's transaction lands.
    let cancel = cancel_offer_instruction(&mut test, MAKER, MAKER_TOKEN_ACCOUNT_A);
    test.run(cancel).succeeds();
    make_offer(&mut test, switched_deposit, switched_receive, TSLAX_MINT).succeeds();

    test.run(take).fails(EscrowError::OfferTermsChanged);

    // The taker still holds their 1 TSLAx and their 1,000 USDC (so they
    // received no USDC), the maker's TSLAx account is still empty, and the
    // switched offer's USDC is still in the vault.
    assert_eq!(
        tokens(&test, TAKER_TOKEN_ACCOUNT_B),
        TAKER_TSLAX,
        "the taker must not pay TSLAx (token B) for a switched offer"
    );
    assert_eq!(
        tokens(&test, TAKER_TOKEN_ACCOUNT_A),
        TAKER_USDC,
        "the taker must receive no USDC (token A) from a switched offer"
    );
    assert_eq!(
        tokens(&test, MAKER_TOKEN_ACCOUNT_B),
        0,
        "the maker must receive no TSLAx (token B) from a switched offer"
    );
    assert_eq!(
        tokens(&test, VAULT),
        switched_deposit,
        "the switched offer's USDC stays in the vault"
    );
}

#[test]
fn test_take_offer_rejects_switched_offer() {
    // The maker re-makes the offer with 1 USDC in the vault instead of 250,
    // for the same 1 TSLAx.
    assert_switched_offer_refused(ONE_USDC, TSLAX_WANTED);
}

#[test]
fn test_take_offer_rejects_switched_offer_wanting_more_token_b() {
    // The maker re-makes the offer asking for 2 TSLAx instead of 1, for the
    // same 250 USDC.
    assert_switched_offer_refused(USDC_OFFERED, 2 * TSLAX_WANTED);
}

/// Every token balance a take could move, in token A and token B: the vault
/// named, the maker's two accounts, and the taker's two accounts.
fn token_balances(test: &Test, vault: Address) -> [u64; 5] {
    [
        vault,
        MAKER_TOKEN_ACCOUNT_A,
        MAKER_TOKEN_ACCOUNT_B,
        TAKER_TOKEN_ACCOUNT_A,
        TAKER_TOKEN_ACCOUNT_B,
    ]
    .map(|address| tokens(test, address))
}

/// A maker with a live offer of 250 USDC for 1 TSLAx, made through
/// `make_offer`, and a taker holding 1,000 USDC and 1 TSLAx.
fn offer_made_and_taker_ready() -> Test {
    let mut test = maker_holding_token_a();
    add_wallet(&mut test, TAKER);
    taker_holding_usdc_and_tslax(&mut test);
    make_offer(&mut test, USDC_OFFERED, TSLAX_WANTED, TSLAX_MINT).succeeds();
    test
}

#[test]
fn test_take_offer_rejects_taker_account_as_maker_token_account_b() {
    let mut test = offer_made_and_taker_ready();
    // The taker names a second TSLAx account of their own as the maker's, so
    // the 1 TSLAx they pay would come back to them and the 250 USDC would
    // cost nothing.
    add_token_account(
        &mut test,
        TAKER_SECOND_TOKEN_ACCOUNT_B,
        TSLAX_MINT,
        TAKER,
        0,
    );
    let balances_before = token_balances(&test, VAULT);

    // has_one(maker_token_account_b) refuses an account other than the one
    // the offer stored at make time.
    let ix = take_offer_with(
        &mut test,
        Take {
            maker_token_account_b: TAKER_SECOND_TOKEN_ACCOUNT_B,
            ..TAKE
        },
        USDC_OFFERED,
        TSLAX_WANTED,
    );
    test.run(ix).fails(Error::HasOne);

    assert_eq!(
        token_balances(&test, VAULT),
        balances_before,
        "no tokens move when the maker's token B account is the taker's"
    );
    assert_eq!(
        tokens(&test, TAKER_SECOND_TOKEN_ACCOUNT_B),
        0,
        "the taker's second TSLAx account receives nothing"
    );
}

#[test]
fn test_take_offer_rejects_vault_of_another_offer() {
    // The maker has two offers open: 250 USDC for 1 TSLAx, and 500 USDC for
    // 2 TSLAx.
    let mut test = offer_made_and_taker_ready();
    let ix = make_offer_instruction(
        &mut test,
        TSLAX_MINT,
        SECOND_VAULT,
        SECOND_OFFER_ID,
        2 * USDC_OFFERED,
        2 * TSLAX_WANTED,
    );
    test.run(ix).succeeds();
    let balances_before = token_balances(&test, VAULT);

    // The taker takes the first offer, paying its 1 TSLAx, but names the
    // second offer's vault so they would receive its 500 USDC.
    // has_one(vault) refuses a vault other than the one the first offer
    // stored at make time.
    let ix = take_offer_with(
        &mut test,
        Take {
            vault: SECOND_VAULT,
            ..TAKE
        },
        USDC_OFFERED,
        TSLAX_WANTED,
    );
    test.run(ix).fails(Error::HasOne);

    assert_eq!(
        token_balances(&test, VAULT),
        balances_before,
        "no tokens move when the vault belongs to another offer"
    );
    assert_eq!(
        tokens(&test, SECOND_VAULT),
        2 * USDC_OFFERED,
        "the second offer's USDC stays in its vault"
    );
}

#[test]
fn test_take_offer_rejects_worthless_token_mint_b() {
    let mut test = offer_made_and_taker_ready();
    // The taker creates their own mint at TSLAx's decimals and holds 1 of its
    // tokens. has_one(maker_token_account_b) holds the maker's side to the
    // TSLAx account the offer stored, so the taker names that account.
    add_mint(
        &mut test,
        WORTHLESS_MINT,
        TAKER,
        TSLAX_WANTED,
        TSLAX_DECIMALS,
    );
    add_token_account(
        &mut test,
        TAKER_WORTHLESS_TOKEN_ACCOUNT,
        WORTHLESS_MINT,
        TAKER,
        TSLAX_WANTED,
    );
    let balances_before = token_balances(&test, VAULT);

    // has_one(token_mint_b) refuses a mint other than the one the offer
    // stored at make time.
    let ix = take_offer_with(
        &mut test,
        Take {
            token_mint_b: WORTHLESS_MINT,
            taker_token_account_b: TAKER_WORTHLESS_TOKEN_ACCOUNT,
            ..TAKE
        },
        USDC_OFFERED,
        TSLAX_WANTED,
    );
    test.run(ix).fails(Error::HasOne);

    assert_eq!(
        token_balances(&test, VAULT),
        balances_before,
        "no tokens move when token B is the taker's own mint"
    );
    assert_eq!(
        tokens(&test, TAKER_WORTHLESS_TOKEN_ACCOUNT),
        TSLAX_WANTED,
        "the taker keeps their worthless tokens"
    );
}
