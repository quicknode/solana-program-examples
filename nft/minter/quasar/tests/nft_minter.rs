use {
    quasar_lang::{
        Address,
        client::{AccountMeta, Instruction},
        wrapper::ProgramId,
    },
    quasar_metadata::{
        MetadataProgram,
        pda::{master_edition_address, metadata_address},
    },
    quasar_nft_minter::{ID, NftMetadataArgs},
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
const RENT: Address = Address::from_str_const("SysvarRent111111111111111111111111111111111");

/// The program and classic SPL Token, with `PAYER` funded.
fn setup() -> Test {
    let mut t = Test::new(ID, "quasar_nft_minter");
    t.add_elf(Token::ID, Test::spl_token_elf());
    t.set(PAYER, SYSTEM, 10_000_000_000, vec![]);
    t
}

#[test]
fn nft_minter_program_loads() {
    // `Test::new` loads the compiled program ELF; reaching this point means
    // the program deploys into the SVM.
    let _ = setup();
}

#[test]
fn spl_mint_to_deposits_one_token() {
    // Test that the SPL Token mint_to CPI works independently.
    let mut t = setup();
    let mut data = vec![0; Mint::LEN];
    Mint {
        mint_authority: COption::Some(PAYER),
        supply: 0,
        decimals: 0,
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

    // Build a raw mint_to instruction to verify the token setup works.
    let mut data = vec![7u8]; // SPL Token MintTo instruction
    data.extend_from_slice(&1u64.to_le_bytes());

    let instruction = Instruction {
        program_id: Token::ID,
        accounts: vec![
            AccountMeta::new(MINT, false),
            AccountMeta::new(TOKEN_ACCOUNT, false),
            AccountMeta::new_readonly(PAYER, true),
        ],
        data,
    };

    t.run(instruction).succeeds();
    assert_eq!(
        TokenAccount::unpack(t.data(&TOKEN_ACCOUNT)).unwrap().amount,
        1
    );
    assert_eq!(Mint::unpack(t.data(&MINT)).unwrap().supply, 1);
}

/// `mint_nft` creates the mint, mints one token, and creates the metadata
/// and master edition through the Metaplex Token Metadata fixture shared
/// with the Anchor version.
#[test]
fn mint_nft_mints_one_token_with_metadata_and_master_edition() {
    let mut t = setup();
    let metaplex = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../anchor/tests/fixtures/mpl_token_metadata.so"
    ))
    .unwrap();
    t.add_elf(MetadataProgram::ID, &metaplex);
    let (metadata, _) = metadata_address(&MINT).unwrap();
    let (edition, _) = master_edition_address(&MINT).unwrap();
    for key in [metadata, edition, MINT, TOKEN_ACCOUNT] {
        t.set(key, SYSTEM, 0, vec![]);
    }

    let accounts = (
        PAYER,
        metadata,
        edition,
        MINT,
        TOKEN_ACCOUNT,
        Token::ID,
        MetadataProgram::ID,
        SYSTEM,
        RENT,
    );
    let args = NftMetadataArgs {
        nft_name: "Quasar NFT".try_into().unwrap(),
        nft_symbol: "QNFT".try_into().unwrap(),
        nft_uri: "https://example.com/nft.json".try_into().unwrap(),
    };
    t.run(quasar_nft_minter::mint_nft::instruction(accounts, args))
        .succeeds();

    let mint = Mint::unpack(t.data(&MINT)).expect("a mint");
    assert_eq!(mint.decimals, 0);
    assert_eq!(mint.supply, 1);
    // The master edition takes over both authorities of the mint.
    assert_eq!(mint.mint_authority, COption::Some(edition));
    assert_eq!(mint.freeze_authority, COption::Some(edition));
    let token_account = TokenAccount::unpack(t.data(&TOKEN_ACCOUNT)).expect("a token account");
    assert_eq!(token_account.owner, PAYER);
    assert_eq!(token_account.amount, 1);
    assert_eq!(t.owner(&metadata), MetadataProgram::ID);
    assert!(
        t.data(&metadata)
            .windows(b"Quasar NFT".len())
            .any(|window| window == b"Quasar NFT"),
        "the metadata holds the NFT's name"
    );
    assert_eq!(t.owner(&edition), MetadataProgram::ID);
}
