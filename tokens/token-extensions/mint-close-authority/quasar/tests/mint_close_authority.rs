use {
    mollusk_svm_programs_token::token2022,
    quasar_lang::{Address, wrapper::ProgramId},
    quasar_spl::token::Token2022,
    quasar_test::Test,
    quasar_token_2022_mint_close_authority::ID,
};

// Deterministic addresses keep tests independent of discovery order.
const SYSTEM: Address = Address::new_from_array([0; 32]);
const PAYER: Address = Address::new_from_array([1; 32]);
const MINT: Address = Address::new_from_array([2; 32]);

/// Initialize creates a mint with the MintCloseAuthority extension, and close
/// then reclaims its lamports to the authority.
#[test]
fn initialize_then_close_reclaims_the_mint() {
    let mut t = Test::new(ID, "quasar_token_2022_mint_close_authority");
    t.add_elf(Token2022::ID, token2022::ELF);
    t.set(PAYER, SYSTEM, 10_000_000_000, vec![]);
    // The mint enters the transaction as an empty system account; the program
    // creates and initializes it via CPI.
    t.set(MINT, SYSTEM, 0, vec![]);

    let accounts = (PAYER, MINT, Token2022::ID, SYSTEM);
    t.run(quasar_token_2022_mint_close_authority::initialize::instruction(accounts, ()))
        .succeeds();

    assert_eq!(t.owner(&MINT), Token2022::ID);
    // 165 base + 1 account-type byte + 4 TLV header
    // + 32 MintCloseAuthority bytes = 202 bytes.
    assert_eq!(t.data(&MINT).len(), 202);

    let accounts = (PAYER, MINT, Token2022::ID);
    t.run(quasar_token_2022_mint_close_authority::close::instruction(
        accounts,
        (),
    ))
    .succeeds();

    // A closed account holds no lamports and no data, and belongs to the
    // System Program again.
    assert_eq!(t.lamports(&MINT), 0, "closed account still holds lamports");
    assert!(t.data(&MINT).is_empty(), "closed account still holds data");
    assert_eq!(t.owner(&MINT), SYSTEM, "closed account is not system-owned");
}
