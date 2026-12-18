use {
    mollusk_svm_programs_token::token2022,
    quasar_lang::{Address, wrapper::ProgramId},
    quasar_spl::token::Token2022,
    quasar_test::Test,
    quasar_token_2022_interest_bearing::{ID, Rate},
};

// Deterministic addresses keep tests independent of discovery order.
const SYSTEM: Address = Address::new_from_array([0; 32]);
const PAYER: Address = Address::new_from_array([1; 32]);
const MINT: Address = Address::new_from_array([2; 32]);

/// Initialize creates a Token-2022 mint with the InterestBearingConfig
/// extension.
#[test]
fn initialize_creates_an_interest_bearing_mint() {
    let mut t = Test::new(ID, "quasar_token_2022_interest_bearing");
    t.add_elf(Token2022::ID, token2022::ELF);
    t.set(PAYER, SYSTEM, 10_000_000_000, vec![]);
    // The mint enters the transaction as an empty system account; the program
    // creates and initializes it via CPI.
    t.set(MINT, SYSTEM, 0, vec![]);

    let accounts = (PAYER, MINT, Token2022::ID, SYSTEM);
    t.run(quasar_token_2022_interest_bearing::initialize::instruction(
        accounts,
        Rate { rate: 500 },
    ))
    .succeeds();

    assert_eq!(t.owner(&MINT), Token2022::ID);
    // 165 base + 1 account-type byte + 4 TLV header
    // + 52 InterestBearingConfig bytes = 222 bytes.
    assert_eq!(t.data(&MINT).len(), 222);
}
