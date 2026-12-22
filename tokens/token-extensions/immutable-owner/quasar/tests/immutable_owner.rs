use {
    mollusk_svm_programs_token::token2022,
    quasar_lang::{Address, wrapper::ProgramId},
    quasar_spl::token::Token2022,
    quasar_test::Test,
    quasar_token_2022_immutable_owner::ID,
    solana_program_option::COption,
    solana_program_pack::Pack,
    spl_token_interface::state::Mint,
};

// Deterministic addresses keep tests independent of discovery order.
const SYSTEM: Address = Address::new_from_array([0; 32]);
const PAYER: Address = Address::new_from_array([1; 32]);
const TOKEN_ACCOUNT: Address = Address::new_from_array([2; 32]);
const MINT: Address = Address::new_from_array([3; 32]);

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

/// Initialize creates a Token-2022 token account with the ImmutableOwner
/// extension.
#[test]
fn initialize_creates_an_immutable_owner_token_account() {
    let mut t = Test::new(ID, "quasar_token_2022_immutable_owner");
    t.add_elf(Token2022::ID, token2022::ELF);
    t.set(PAYER, SYSTEM, 10_000_000_000, vec![]);
    add_mint(&mut t, PAYER, 2);
    // The token account enters the transaction as an empty system account;
    // the program creates and initializes it via CPI.
    t.set(TOKEN_ACCOUNT, SYSTEM, 0, vec![]);

    let accounts = (PAYER, TOKEN_ACCOUNT, MINT, Token2022::ID, SYSTEM);
    t.run(quasar_token_2022_immutable_owner::initialize::instruction(
        accounts,
        (),
    ))
    .succeeds();

    assert_eq!(t.owner(&TOKEN_ACCOUNT), Token2022::ID);
    let data = t.data(&TOKEN_ACCOUNT);
    // 165 base + 1 account-type byte + 4 TLV header (ImmutableOwner is
    // zero-size) = 170 bytes.
    assert_eq!(data.len(), 170);
    // Balance is zero. `Account::unpack` cannot read it: it expects the
    // strict 165-byte base layout, which rejects extended Token-2022
    // accounts. The amount field lives at bytes 64..72 in both layouts.
    assert_eq!(&data[64..72], &0u64.to_le_bytes());
}
