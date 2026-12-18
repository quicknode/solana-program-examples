use {
    quasar_create_token::{Amount, Decimals, ID},
    quasar_lang::{Address, wrapper::ProgramId},
    quasar_spl::token::Token,
    quasar_test::Test,
    solana_program_option::COption,
    solana_program_pack::Pack,
    spl_token_interface::state::{Account as TokenAccount, AccountState, Mint},
};

// Deterministic addresses keep tests independent of discovery order.
const SYSTEM: Address = Address::new_from_array([0; 32]);
const PAYER: Address = Address::new_from_array([1; 32]);
const MINT: Address = Address::new_from_array([2; 32]);
const TOKEN_ACCOUNT: Address = Address::new_from_array([3; 32]);

/// The program and classic SPL Token, with `PAYER` funded.
fn setup() -> Test {
    let mut t = Test::new(ID, "quasar_create_token");
    t.add_elf(Token::ID, Test::spl_token_elf());
    t.set(PAYER, SYSTEM, 10_000_000_000, vec![]);
    t
}

#[test]
fn create_token_initializes_the_mint_with_requested_decimals() {
    let mut t = setup();
    // The mint enters the transaction as an empty system account; the
    // program creates and initializes it via CPI.
    t.set(MINT, SYSTEM, 0, vec![]);

    // Deliberately not 9: proves the decimals instruction argument reaches
    // the initialize_mint2 CPI instead of being hardcoded.
    let requested_decimals = 6u8;

    // The mint is a fresh keypair account that must co-sign create_account.
    // The accounts struct types it UncheckedAccount, so the generated builder
    // marks it writable only; flip the signer bit on the built instruction
    // (field order: payer, mint, token_program, system_program).
    let mut instruction = quasar_create_token::create_token::instruction(
        (PAYER, MINT, Token::ID, SYSTEM),
        Decimals {
            decimals: requested_decimals,
        },
    );
    instruction.accounts[1].is_signer = true;

    t.run(instruction).succeeds();

    // The created mint must carry the requested decimals and the payer as
    // its mint authority.
    let mint_state = Mint::unpack(t.data(&MINT)).expect("valid mint");
    assert_eq!(mint_state.decimals, requested_decimals);
    assert_eq!(mint_state.mint_authority, COption::Some(PAYER));
}

#[test]
fn mint_tokens_mints_the_exact_minor_unit_amount() {
    let mut t = setup();
    let mut data = vec![0; Mint::LEN];
    Mint {
        mint_authority: COption::Some(PAYER),
        supply: 0,
        decimals: 9,
        is_initialized: true,
        freeze_authority: COption::None,
    }
    .pack_into_slice(&mut data);
    let lamports = t.rent(Mint::LEN);
    t.set(MINT, Token::ID, lamports, data);

    let mut data = vec![0; TokenAccount::LEN];
    TokenAccount {
        mint: MINT,
        owner: PAYER,
        state: AccountState::Initialized,
        ..TokenAccount::default()
    }
    .pack_into_slice(&mut data);
    let lamports = t.rent(TokenAccount::LEN);
    t.set(TOKEN_ACCOUNT, Token::ID, lamports, data);

    let amount = 1_000_000_000u64;

    // The handler mints exactly the minor-unit amount passed: no decimal
    // scaling.
    let accounts = (PAYER, MINT, TOKEN_ACCOUNT, Token::ID);
    t.run(quasar_create_token::mint_tokens::instruction(
        accounts,
        Amount { amount },
    ))
    .succeeds();

    let token_account = TokenAccount::unpack(t.data(&TOKEN_ACCOUNT)).expect("a token account");
    assert_eq!(token_account.amount, amount);
    assert_eq!(Mint::unpack(t.data(&MINT)).expect("a mint").supply, amount);
}
