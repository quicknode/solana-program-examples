use {
    mollusk_svm_programs_token::token2022,
    quasar_lang::{Address, wrapper::ProgramId},
    quasar_spl::token::Token2022,
    quasar_test::Test,
    quasar_token_2022_basics::{Amount, ID},
    solana_program_option::COption,
    solana_program_pack::Pack,
    spl_token_interface::state::{Account as TokenAccount, AccountState, Mint},
};

// Deterministic addresses keep tests independent of discovery order.
const SYSTEM: Address = Address::new_from_array([0; 32]);
const AUTHORITY: Address = Address::new_from_array([1; 32]);
const MINT: Address = Address::new_from_array([2; 32]);
const RECEIVER_TA: Address = Address::new_from_array([3; 32]);
const SENDER: Address = Address::new_from_array([4; 32]);
const FROM_TA: Address = Address::new_from_array([5; 32]);
const TO_TA: Address = Address::new_from_array([6; 32]);

/// The program and Token-2022, with `wallet` funded.
fn setup(wallet: Address) -> Test {
    let mut t = Test::new(ID, "quasar_token_2022_basics");
    t.add_elf(Token2022::ID, token2022::ELF);
    t.set(wallet, SYSTEM, 10_000_000_000, vec![]);
    t
}

/// A Token-2022 mint with no extensions: the base mint layout.
fn add_mint(t: &mut Test, authority: Address, decimals: u8) {
    let mut data = vec![0; Mint::LEN];
    Mint {
        mint_authority: COption::Some(authority),
        supply: 0,
        decimals,
        is_initialized: true,
        freeze_authority: COption::None,
    }
    .pack_into_slice(&mut data);
    let lamports = t.rent(Mint::LEN);
    t.set(MINT, Token2022::ID, lamports, data);
}

/// A Token-2022 token account with no extensions: the base account layout.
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
    t.set(key, Token2022::ID, lamports, data);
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
fn mint_token_mints_to_the_receiver() {
    let mut t = setup(AUTHORITY);
    add_mint(&mut t, AUTHORITY, 6);
    add_token_account(&mut t, RECEIVER_TA, AUTHORITY, 0);

    let accounts = (AUTHORITY, MINT, RECEIVER_TA, Token2022::ID);
    t.run(quasar_token_2022_basics::mint_token::instruction(
        accounts,
        Amount { amount: 1_000_000 },
    ))
    .succeeds();

    assert_eq!(token_amount(&t, &RECEIVER_TA), 1_000_000);
    assert_eq!(supply(&t), 1_000_000);
}

#[test]
fn transfer_token_moves_tokens_via_transfer_checked() {
    let mut t = setup(SENDER);
    add_mint(&mut t, SENDER, 6);
    add_token_account(&mut t, FROM_TA, SENDER, 1_000);
    add_token_account(&mut t, TO_TA, SENDER, 0);

    let accounts = (SENDER, FROM_TA, MINT, TO_TA, Token2022::ID);
    t.run(quasar_token_2022_basics::transfer_token::instruction(
        accounts,
        Amount { amount: 500 },
    ))
    .succeeds();

    assert_eq!(token_amount(&t, &FROM_TA), 500);
    assert_eq!(token_amount(&t, &TO_TA), 500);
}
