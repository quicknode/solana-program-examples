use {
    mollusk_svm_programs_token::token2022,
    quasar_lang::{Address, wrapper::ProgramId},
    quasar_spl::token::Token2022,
    quasar_test::Test,
    quasar_token_2022_cpi_guard::ID,
    solana_program_option::COption,
    solana_program_pack::Pack,
    spl_token_interface::state::{Account as TokenAccount, AccountState, Mint},
};

// Deterministic addresses keep tests independent of discovery order.
const SYSTEM: Address = Address::new_from_array([0; 32]);
const SENDER: Address = Address::new_from_array([1; 32]);
const SENDER_TA: Address = Address::new_from_array([2; 32]);
const MINT: Address = Address::new_from_array([3; 32]);
const RECIPIENT_TA: Address = Address::new_from_array([4; 32]);

/// A Token-2022 mint with no extensions: the base mint layout.
fn add_mint(t: &mut Test, authority: Address, supply: u64, decimals: u8) {
    let mut data = vec![0; Mint::LEN];
    Mint {
        mint_authority: COption::Some(authority),
        supply,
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

/// CPI transfer_checked without CPI Guard enabled succeeds.
#[test]
fn cpi_transfer_succeeds_without_cpi_guard() {
    let mut t = Test::new(ID, "quasar_token_2022_cpi_guard");
    t.add_elf(Token2022::ID, token2022::ELF);
    t.set(SENDER, SYSTEM, 10_000_000_000, vec![]);
    add_mint(&mut t, SENDER, 1_000, 9);
    add_token_account(&mut t, SENDER_TA, SENDER, 100);
    add_token_account(&mut t, RECIPIENT_TA, SENDER, 0);

    let accounts = (SENDER, SENDER_TA, MINT, RECIPIENT_TA, Token2022::ID);
    t.run(quasar_token_2022_cpi_guard::cpi_transfer::instruction(
        accounts,
        (),
    ))
    .succeeds();

    assert_eq!(token_amount(&t, &SENDER_TA), 99);
    assert_eq!(token_amount(&t, &RECIPIENT_TA), 1);
}
