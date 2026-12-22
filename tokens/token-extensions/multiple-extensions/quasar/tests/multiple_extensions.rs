use {
    mollusk_svm_programs_token::token2022,
    quasar_lang::{Address, wrapper::ProgramId},
    quasar_spl::token::Token2022,
    quasar_test::Test,
    quasar_token_2022_multiple_extensions::ID,
};

// Deterministic addresses keep tests independent of discovery order.
const SYSTEM: Address = Address::new_from_array([0; 32]);
const PAYER: Address = Address::new_from_array([1; 32]);
const MINT: Address = Address::new_from_array([2; 32]);

/// Initialize creates a Token-2022 mint with the MintCloseAuthority and
/// NonTransferable extensions.
#[test]
fn initialize_creates_a_mint_with_multiple_extensions() {
    let mut t = Test::new(ID, "quasar_token_2022_multiple_extensions");
    t.add_elf(Token2022::ID, token2022::ELF);
    t.set(PAYER, SYSTEM, 10_000_000_000, vec![]);
    // The mint enters the transaction as an empty system account; the program
    // creates and initializes it via CPI.
    t.set(MINT, SYSTEM, 0, vec![]);

    let accounts = (PAYER, MINT, Token2022::ID, SYSTEM);
    t.run(quasar_token_2022_multiple_extensions::initialize::instruction(accounts, ()))
        .succeeds();

    assert_eq!(t.owner(&MINT), Token2022::ID);
    let data = t.data(&MINT);
    // 165 base + 1 account-type byte + (4 TLV header + 32) MintCloseAuthority
    // + (4 TLV header + 0) NonTransferable = 206 bytes.
    assert_eq!(data.len(), 206);

    // Extensions are laid out as type (u16), length (u16), value, in the order
    // they were initialized. MintCloseAuthority is extension type 3 and holds
    // the close authority's address.
    let extensions = &data[166..];
    assert_eq!(u16::from_le_bytes([extensions[0], extensions[1]]), 3);
    assert_eq!(u16::from_le_bytes([extensions[2], extensions[3]]), 32);
    assert_eq!(&extensions[4..36], PAYER.as_ref());
    // NonTransferable is extension type 9, with no data.
    assert_eq!(u16::from_le_bytes([extensions[36], extensions[37]]), 9);
    assert_eq!(u16::from_le_bytes([extensions[38], extensions[39]]), 0);
}
