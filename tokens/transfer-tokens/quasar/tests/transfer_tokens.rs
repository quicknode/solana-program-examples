use {
    quasar_lang::{Address, wrapper::ProgramId},
    quasar_spl::token::Token,
    quasar_test::Test,
    quasar_transfer_tokens::{Amount, ID},
    solana_program_option::COption,
    solana_program_pack::Pack,
    spl_token_interface::state::{Account as TokenAccount, AccountState, Mint},
};

// Deterministic addresses keep tests independent of discovery order.
const SYSTEM: Address = Address::new_from_array([0; 32]);
const AUTHORITY: Address = Address::new_from_array([1; 32]);
const SENDER: Address = Address::new_from_array([2; 32]);
const RECIPIENT: Address = Address::new_from_array([3; 32]);
const MINT: Address = Address::new_from_array([4; 32]);
const SENDER_TOKEN_ACCOUNT: Address = Address::new_from_array([5; 32]);
const RECIPIENT_TOKEN_ACCOUNT: Address = Address::new_from_array([6; 32]);

/// The program and classic SPL Token, with `AUTHORITY` and `SENDER` funded.
fn setup() -> Test {
    let mut t = Test::new(ID, "quasar_transfer_tokens");
    t.add_elf(Token::ID, Test::spl_token_elf());
    for wallet in [AUTHORITY, SENDER] {
        t.set(wallet, SYSTEM, 10_000_000_000, vec![]);
    }
    t
}

fn add_mint(t: &mut Test, supply: u64) {
    let mut data = vec![0; Mint::LEN];
    Mint {
        mint_authority: COption::Some(AUTHORITY),
        supply,
        decimals: 9,
        is_initialized: true,
        freeze_authority: COption::None,
    }
    .pack_into_slice(&mut data);
    let lamports = t.rent(Mint::LEN);
    t.set(MINT, Token::ID, lamports, data);
}

fn add_token_account(t: &mut Test, key: Address, owner: Address, amount: u64) {
    let mut data = vec![0; TokenAccount::LEN];
    TokenAccount {
        mint: MINT,
        owner,
        amount,
        state: AccountState::Initialized,
        ..TokenAccount::default()
    }
    .pack_into_slice(&mut data);
    let lamports = t.rent(TokenAccount::LEN);
    t.set(key, Token::ID, lamports, data);
}

fn token_amount(t: &Test, key: &Address) -> u64 {
    TokenAccount::unpack(t.data(key))
        .expect("a token account")
        .amount
}

fn supply(t: &Test) -> u64 {
    Mint::unpack(t.data(&MINT)).expect("a mint").supply
}

#[test]
fn mint_tokens_mints_the_exact_minor_unit_amount() {
    let mut t = setup();
    add_mint(&mut t, 0);
    add_token_account(&mut t, RECIPIENT_TOKEN_ACCOUNT, AUTHORITY, 0);

    let amount = 1_000_000_000u64;
    let accounts = (AUTHORITY, MINT, RECIPIENT_TOKEN_ACCOUNT, Token::ID);
    t.run(quasar_transfer_tokens::mint_tokens::instruction(
        accounts,
        Amount { amount },
    ))
    .succeeds();

    assert_eq!(token_amount(&t, &RECIPIENT_TOKEN_ACCOUNT), amount);
    assert_eq!(supply(&t), amount);
}

#[test]
fn transfer_tokens_moves_tokens_between_accounts() {
    let mut t = setup();
    add_mint(&mut t, 10_000);
    add_token_account(&mut t, SENDER_TOKEN_ACCOUNT, SENDER, 10_000);
    add_token_account(&mut t, RECIPIENT_TOKEN_ACCOUNT, RECIPIENT, 0);

    let amount = 500u64;
    let accounts = (
        SENDER,
        SENDER_TOKEN_ACCOUNT,
        RECIPIENT_TOKEN_ACCOUNT,
        Token::ID,
    );
    t.run(quasar_transfer_tokens::transfer_tokens::instruction(
        accounts,
        Amount { amount },
    ))
    .succeeds();

    assert_eq!(token_amount(&t, &SENDER_TOKEN_ACCOUNT), 10_000 - amount);
    assert_eq!(token_amount(&t, &RECIPIENT_TOKEN_ACCOUNT), amount);
}
