use {
    quasar_lang::{Address, wrapper::ProgramId},
    quasar_pda_mint_authority::{Amount, Decimals, ID},
    quasar_spl::token::Token,
    quasar_test::Test,
    solana_program_option::COption,
    solana_program_pack::Pack,
    spl_token_interface::state::{Account as TokenAccount, AccountState, Mint},
};

// Deterministic addresses keep tests independent of discovery order.
const SYSTEM: Address = Address::new_from_array([0; 32]);
const PAYER: Address = Address::new_from_array([1; 32]);
const TOKEN_ACCOUNT: Address = Address::new_from_array([2; 32]);

/// Lamports that keep an account with no data rent exempt.
const RENT_MINIMUM_FOR_EMPTY_ACCOUNT: u64 = 890_880;

fn mint_pda() -> Address {
    Address::find_program_address(&[b"mint"], &ID).0
}

/// The program and classic SPL Token, with `PAYER` funded.
fn setup() -> Test {
    let mut t = Test::new(ID, "quasar_pda_mint_authority");
    t.add_elf(Token::ID, Test::spl_token_elf());
    t.set(PAYER, SYSTEM, 10_000_000_000, vec![]);
    t
}

fn create_mint(t: &mut Test, decimals: u8) -> quasar_test::Outcome {
    let accounts = (PAYER, mint_pda(), Token::ID, SYSTEM);
    t.run(quasar_pda_mint_authority::create_mint::instruction(
        accounts,
        Decimals { decimals },
    ))
}

#[test]
fn create_mint_initializes_the_pda_mint_as_its_own_authority() {
    let mut t = setup();
    let mint_pda = mint_pda();
    // The mint enters the transaction as an empty system account; the
    // program creates and initializes it via CPI.
    t.set(mint_pda, SYSTEM, 0, vec![]);

    // Deliberately not 9: proves the decimals instruction argument reaches
    // the initialize_mint2 CPI instead of being hardcoded.
    let requested_decimals = 6u8;

    create_mint(&mut t, requested_decimals).succeeds();

    // The created mint must carry the requested decimals, and be its own
    // mint authority.
    let mint_state = Mint::unpack(t.data(&mint_pda)).expect("valid mint");
    assert_eq!(mint_state.decimals, requested_decimals);
    assert_eq!(mint_state.mint_authority, COption::Some(mint_pda));
}

/// The mint's address is a program derived address that anyone can work out,
/// and anyone can send SOL to any address. Mallory sends the rent minimum for
/// an empty account to the mint address before the token exists. The System Program's `CreateAccount`
/// refuses an address that already holds lamports, so a `create_mint` built
/// on `CreateAccount` alone would fail for good.
#[test]
fn create_mint_succeeds_when_the_mint_address_already_holds_lamports() {
    let mut t = setup();
    let mint_pda = mint_pda();

    // Mallory's SOL arrives at the mint address: the smallest balance an
    // address can hold, the rent minimum for an account with no data.
    t.set(mint_pda, SYSTEM, RENT_MINIMUM_FOR_EMPTY_ACCOUNT, vec![]);

    create_mint(&mut t, 9).succeeds();

    let mint_state = Mint::unpack(t.data(&mint_pda)).expect("valid mint");
    assert_eq!(mint_state.mint_authority, COption::Some(mint_pda));
    assert_eq!(t.owner(&mint_pda), Token::ID);
}

#[test]
fn mint_tokens_mints_with_the_pda_authority() {
    let mut t = setup();
    let mint_pda = mint_pda();

    // The mint authority is the mint PDA itself.
    let mut data = vec![0; Mint::LEN];
    Mint {
        mint_authority: COption::Some(mint_pda),
        supply: 0,
        decimals: 9,
        is_initialized: true,
        freeze_authority: COption::None,
    }
    .pack_into_slice(&mut data);
    let lamports = t.rent(Mint::LEN);
    t.set(mint_pda, Token::ID, lamports, data);

    let mut data = vec![0; TokenAccount::LEN];
    TokenAccount {
        mint: mint_pda,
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
    let accounts = (PAYER, mint_pda, TOKEN_ACCOUNT, Token::ID);
    t.run(quasar_pda_mint_authority::mint_tokens::instruction(
        accounts,
        Amount { amount },
    ))
    .succeeds();

    let token_account = TokenAccount::unpack(t.data(&TOKEN_ACCOUNT)).expect("a token account");
    assert_eq!(token_account.amount, amount);
    assert_eq!(
        Mint::unpack(t.data(&mint_pda)).expect("a mint").supply,
        amount
    );
}
