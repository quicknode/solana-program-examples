use {
    quasar_lang::{Address, wrapper::ProgramId},
    quasar_metadata::{MetadataProgram, pda::metadata_address},
    quasar_spl::token::Token,
    quasar_test::Test,
    quasar_token_minter::{Amount, ID, TokenMetadataArgs},
    solana_program_option::COption,
    solana_program_pack::Pack,
    spl_token_interface::state::{Account as TokenAccount, AccountState, Mint},
};

// Deterministic addresses keep tests independent of discovery order.
const SYSTEM: Address = Address::new_from_array([0; 32]);
const AUTHORITY: Address = Address::new_from_array([1; 32]);
const RECIPIENT: Address = Address::new_from_array([2; 32]);
const MINT: Address = Address::new_from_array([3; 32]);
const TOKEN_ACCOUNT: Address = Address::new_from_array([4; 32]);

/// Decimals configured by the mint fixture below, matching the decimals
/// `create_token` gives the mints it creates.
const MINT_DECIMALS: u32 = 9;

/// Converts a whole-token (major unit) count to minor units, the form the
/// program's `mint_token` handler takes amounts in.
fn to_minor_units(major_units: u64) -> u64 {
    major_units.checked_mul(10u64.pow(MINT_DECIMALS)).unwrap()
}

/// The program and classic SPL Token, with `AUTHORITY` funded.
fn setup() -> Test {
    let mut t = Test::new(ID, "quasar_token_minter");
    t.add_elf(Token::ID, Test::spl_token_elf());
    t.set(AUTHORITY, SYSTEM, 10_000_000_000, vec![]);
    t.set(RECIPIENT, SYSTEM, 0, vec![]);
    t
}

#[test]
fn mint_token_mints_the_exact_minor_unit_amount() {
    let mut t = setup();
    let mut data = vec![0; Mint::LEN];
    Mint {
        mint_authority: COption::Some(AUTHORITY),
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
        owner: RECIPIENT,
        state: AccountState::Initialized,
        ..TokenAccount::default()
    }
    .pack_into_slice(&mut data);
    let lamports = t.rent(TokenAccount::LEN);
    t.set(TOKEN_ACCOUNT, Token::ID, lamports, data);

    let amount = to_minor_units(100);

    // The recipient's token account balance is the exact minor-unit amount
    // requested - the program performs no onchain scaling.
    let accounts = (AUTHORITY, RECIPIENT, MINT, TOKEN_ACCOUNT, Token::ID, SYSTEM);
    t.run(quasar_token_minter::mint_token::instruction(
        accounts,
        Amount { amount },
    ))
    .succeeds();

    let token_account = TokenAccount::unpack(t.data(&TOKEN_ACCOUNT)).expect("a token account");
    assert_eq!(token_account.amount, amount);
}

/// `create_token` creates the mint, with the payer as mint and freeze
/// authority, and its Metaplex metadata account, through the Metaplex Token
/// Metadata fixture shared with the Anchor version.
#[test]
fn create_token_creates_the_mint_and_its_metadata() {
    let mut t = setup();
    let metaplex = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../anchor/tests/fixtures/mpl_token_metadata.so"
    ))
    .unwrap();
    t.add_elf(MetadataProgram::ID, &metaplex);
    let (metadata, _) = metadata_address(&MINT).unwrap();
    t.set(MINT, SYSTEM, 0, vec![]);
    t.set(metadata, SYSTEM, 0, vec![]);
    let rent = Address::from_str_const("SysvarRent111111111111111111111111111111111");

    let accounts = (
        AUTHORITY,
        MINT,
        metadata,
        Token::ID,
        MetadataProgram::ID,
        SYSTEM,
        rent,
    );
    let args = TokenMetadataArgs {
        token_name: "Quasar Token".try_into().unwrap(),
        token_symbol: "QT".try_into().unwrap(),
        token_uri: "https://example.com/token.json".try_into().unwrap(),
    };
    t.run(quasar_token_minter::create_token::instruction(
        accounts, args,
    ))
    .succeeds();

    let mint = Mint::unpack(t.data(&MINT)).expect("a mint");
    assert_eq!(mint.decimals, 9);
    assert_eq!(mint.mint_authority, COption::Some(AUTHORITY));
    assert_eq!(mint.freeze_authority, COption::Some(AUTHORITY));
    assert_eq!(t.owner(&metadata), MetadataProgram::ID);
    let data = t.data(&metadata);
    assert!(
        data.windows(b"Quasar Token".len())
            .any(|window| window == b"Quasar Token"),
        "the metadata holds the token's name"
    );
}
