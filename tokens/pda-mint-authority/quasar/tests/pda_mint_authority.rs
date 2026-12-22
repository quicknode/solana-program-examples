use {
    quasar_lang::{Address, wrapper::ProgramId},
    quasar_pda_mint_authority::{Amount, Decimals, ID, TokenMinterError},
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
const MALLORY: Address = Address::new_from_array([3; 32]);

/// Lamports that keep an account with no data rent exempt.
const RENT_MINIMUM_FOR_EMPTY_ACCOUNT: u64 = 890_880;

fn mint_pda() -> Address {
    Address::find_program_address(&[b"mint"], &ID).0
}

fn mint_authority_pda() -> Address {
    Address::find_program_address(&[b"mint_authority"], &ID).0
}

/// The loader that owns every upgradeable program and its `ProgramData`
/// account.
const UPGRADEABLE_LOADER_ID: Address =
    Address::from_str_const("BPFLoaderUpgradeab1e11111111111111111111111");

/// The `ProgramData` account the loader keeps for this program.
fn program_data_address() -> Address {
    Address::find_program_address(&[ID.as_ref()], &UPGRADEABLE_LOADER_ID).0
}

/// Install this program's `ProgramData` account naming `upgrade_authority`,
/// as a real deploy by that wallet would. The layout is a 4-byte tag, an
/// 8-byte slot, a 1-byte "has authority" flag, then the authority's address.
fn add_program_data(t: &mut Test, upgrade_authority: Address) {
    let mut data = vec![3, 0, 0, 0];
    data.extend_from_slice(&0u64.to_le_bytes());
    data.push(1);
    data.extend_from_slice(upgrade_authority.as_ref());
    t.set(
        program_data_address(),
        UPGRADEABLE_LOADER_ID,
        1_000_000_000,
        data,
    );
}

/// The program and classic SPL Token, with `PAYER` funded. `PAYER` deployed
/// the program, so it is the upgrade authority and the only wallet that can
/// create the token.
fn setup() -> Test {
    let mut t = Test::new(ID, "quasar_pda_mint_authority");
    t.add_elf(Token::ID, Test::spl_token_elf());
    t.set(PAYER, SYSTEM, 10_000_000_000, vec![]);
    add_program_data(&mut t, PAYER);
    t
}

fn create_mint(t: &mut Test, decimals: u8) -> quasar_test::Outcome {
    create_mint_as(t, PAYER, decimals)
}

fn create_mint_as(t: &mut Test, payer: Address, decimals: u8) -> quasar_test::Outcome {
    let accounts = (
        payer,
        program_data_address(),
        mint_pda(),
        mint_authority_pda(),
        Token::ID,
        SYSTEM,
    );
    t.run(quasar_pda_mint_authority::create_mint::instruction(
        accounts,
        Decimals { decimals },
    ))
}

#[test]
fn create_mint_initializes_the_pda_mint_with_the_pda_authority() {
    let mut t = setup();
    let mint_pda = mint_pda();
    // The mint enters the transaction as an empty system account; the
    // program creates and initializes it via CPI. The authority PDA holds no
    // data and stays an empty system account.
    t.set(mint_pda, SYSTEM, 0, vec![]);
    t.set(mint_authority_pda(), SYSTEM, 0, vec![]);

    // Deliberately not 9: proves the decimals instruction argument reaches
    // the initialize_mint2 CPI instead of being hardcoded.
    let requested_decimals = 6u8;

    create_mint(&mut t, requested_decimals).succeeds();

    // The created mint must carry the requested decimals, with the
    // authority PDA as its mint authority.
    let mint_state = Mint::unpack(t.data(&mint_pda)).expect("valid mint");
    assert_eq!(mint_state.decimals, requested_decimals);
    assert_eq!(
        mint_state.mint_authority,
        COption::Some(mint_authority_pda())
    );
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
    t.set(mint_authority_pda(), SYSTEM, 0, vec![]);

    create_mint(&mut t, 9).succeeds();

    let mint_state = Mint::unpack(t.data(&mint_pda)).expect("valid mint");
    assert_eq!(
        mint_state.mint_authority,
        COption::Some(mint_authority_pda())
    );
    assert_eq!(t.owner(&mint_pda), Token::ID);
}

/// Maria (`PAYER`) deployed the program, so she is its upgrade authority.
/// Before she has created the token, Mallory calls `create_mint` with
/// decimals of her own. The token can only be created once and its decimals
/// cannot be changed, so if the first caller were accepted, Mallory would
/// set them for good.
#[test]
fn only_the_upgrade_authority_can_create_the_token() {
    let mut t = setup();
    t.set(MALLORY, SYSTEM, 10_000_000_000, vec![]);
    let mint_pda = mint_pda();
    t.set(mint_pda, SYSTEM, 0, vec![]);
    t.set(mint_authority_pda(), SYSTEM, 0, vec![]);

    create_mint_as(&mut t, MALLORY, 0).fails(TokenMinterError::NotUpgradeAuthority);
    assert!(
        t.data(&mint_pda).is_empty() && t.lamports(&mint_pda) == 0,
        "Mallory created the token"
    );

    // Maria creates the token with the decimals she chose.
    create_mint(&mut t, 9).succeeds();
    let mint_state = Mint::unpack(t.data(&mint_pda)).expect("valid mint");
    assert_eq!(mint_state.decimals, 9);
}

/// A mint at the mint PDA whose mint authority is `authority`, and an empty
/// token account for it owned by `PAYER`.
fn set_mint_and_token_account(t: &mut Test, authority: Address) {
    let mint_pda = mint_pda();
    let mut data = vec![0; Mint::LEN];
    Mint {
        mint_authority: COption::Some(authority),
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
}

fn mint_tokens(t: &mut Test, mint_authority: Address, amount: u64) -> quasar_test::Outcome {
    let accounts = (PAYER, mint_pda(), mint_authority, TOKEN_ACCOUNT, Token::ID);
    t.run(quasar_pda_mint_authority::mint_tokens::instruction(
        accounts,
        Amount { amount },
    ))
}

#[test]
fn mint_tokens_mints_with_the_pda_authority() {
    let mut t = setup();
    let mint_pda = mint_pda();
    set_mint_and_token_account(&mut t, mint_authority_pda());
    t.set(mint_authority_pda(), SYSTEM, 0, vec![]);

    let amount = 1_000_000_000u64;

    // The handler mints exactly the minor-unit amount passed: no decimal
    // scaling.
    mint_tokens(&mut t, mint_authority_pda(), amount).succeeds();

    let token_account = TokenAccount::unpack(t.data(&TOKEN_ACCOUNT)).expect("a token account");
    assert_eq!(token_account.amount, amount);
    assert_eq!(
        Mint::unpack(t.data(&mint_pda)).expect("a mint").supply,
        amount
    );
}

/// The program signs only for the canonical `["mint_authority"]` PDA, so an
/// account passed in its place is refused before any call to the Token
/// program.
#[test]
fn mint_tokens_refuses_an_account_that_is_not_the_authority_pda() {
    let mut t = setup();
    // Mallory makes herself the mint's authority in this test's setup, then
    // passes her own address where the authority PDA belongs.
    set_mint_and_token_account(&mut t, MALLORY);
    t.set(MALLORY, SYSTEM, 1_000_000_000, vec![]);

    mint_tokens(&mut t, MALLORY, 1).fails(quasar_lang::prelude::ProgramError::InvalidSeeds);
    assert_eq!(
        TokenAccount::unpack(t.data(&TOKEN_ACCOUNT))
            .expect("a token account")
            .amount,
        0
    );
}

/// The Token program, not this program, checks that the signer is the
/// mint's authority: the authority PDA cannot mint tokens of a mint that
/// names another authority.
#[test]
fn mint_tokens_fails_for_a_mint_with_another_authority() {
    let mut t = setup();
    set_mint_and_token_account(&mut t, MALLORY);
    t.set(mint_authority_pda(), SYSTEM, 0, vec![]);

    // SPL Token's `OwnerMismatch` (custom error 4).
    mint_tokens(&mut t, mint_authority_pda(), 1)
        .fails(quasar_lang::prelude::ProgramError::Custom(4));
}
