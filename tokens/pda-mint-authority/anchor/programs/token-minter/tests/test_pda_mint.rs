use {
    anchor_lang::{
        solana_program::instruction::Instruction, system_program, Address, InstructionData,
        ToAccountMetas,
    },
    anchor_v2_testing::{litesvm::LiteSVM, Keypair, Signer},
    solana_kite::{create_wallet, get_token_account_balance, send_transaction_from_instructions},
    token_minter::errors::TokenMinterError,
};

/// Decimals configured by the program's `mint::decimals` constraint in
/// `CreateTokenAccountConstraints`.
const MINT_DECIMALS: u32 = 9;

/// Converts a whole-token (major unit) count to minor units, the form the
/// program's `mint_token` handler takes amounts in.
fn to_minor_units(major_units: u64) -> u64 {
    major_units.checked_mul(10u64.pow(MINT_DECIMALS)).unwrap()
}

fn metadata_program_id() -> Address {
    "metaqbxxUerdq28cj1RbAWkYQm3ybzjb6a8bt518x1s"
        .parse()
        .unwrap()
}

fn token_program_id() -> Address {
    "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA"
        .parse()
        .unwrap()
}

fn associated_token_program_id() -> Address {
    "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL"
        .parse()
        .unwrap()
}

fn rent_sysvar_id() -> Address {
    "SysvarRent111111111111111111111111111111111"
        .parse()
        .unwrap()
}

fn derive_metadata_pda(mint: &Address) -> Address {
    let metadata_pid = metadata_program_id();
    let (pda, _bump) = Address::find_program_address(
        &[b"metadata", metadata_pid.as_ref(), mint.as_ref()],
        &metadata_pid,
    );
    pda
}

fn derive_ata(wallet: &Address, mint: &Address) -> Address {
    let (ata, _bump) = Address::find_program_address(
        &[wallet.as_ref(), token_program_id().as_ref(), mint.as_ref()],
        &associated_token_program_id(),
    );
    ata
}

fn setup() -> (LiteSVM, Address, Keypair) {
    let program_id = token_minter::id();
    let mut svm = anchor_v2_testing::svm();

    let program_bytes = include_bytes!("../../../target/deploy/token_minter.so");
    svm.add_program(program_id, program_bytes).unwrap();

    let metadata_bytes = include_bytes!("../../../tests/fixtures/mpl_token_metadata.so");
    svm.add_program(metadata_program_id(), metadata_bytes)
        .unwrap();

    // `payer` deployed the program, so it is the upgrade authority and the
    // only wallet that can create the token.
    let payer = create_wallet(&mut svm, 10_000_000_000).unwrap();
    set_upgrade_authority(&mut svm, &program_id, &payer.pubkey());
    (svm, program_id, payer)
}

/// The `ProgramData` account the loader keeps for the program.
fn program_data_address(program_id: &Address) -> Address {
    let loader: Address = "BPFLoaderUpgradeab1e11111111111111111111111"
        .parse()
        .unwrap();
    Address::find_program_address(&[program_id.as_ref()], &loader).0
}

/// LiteSVM deploys programs with no upgrade authority. This writes
/// `upgrade_authority` into the program's `ProgramData` account, as a real
/// deploy by that wallet would. The layout is a 4-byte tag, an 8-byte slot, a
/// 1-byte "has authority" flag, then the authority's address.
fn set_upgrade_authority(svm: &mut LiteSVM, program_id: &Address, upgrade_authority: &Address) {
    let program_data = program_data_address(program_id);
    let mut account = svm
        .get_account(&program_data)
        .expect("LiteSVM creates the ProgramData account");
    account.data[12] = 1;
    account.data[13..45].copy_from_slice(upgrade_authority.as_ref());
    svm.set_account(program_data, account).unwrap();
}

#[test]
fn test_create_token_and_mint() {
    let (mut svm, program_id, payer) = setup();

    // Derive the PDA mint account (seeds = [b"mint"])
    let (mint_pda, _bump) = Address::find_program_address(&[b"mint"], &program_id);
    let metadata_account = derive_metadata_pda(&mint_pda);

    // 1. Create token
    let create_ix = Instruction::new_with_bytes(
        program_id,
        &token_minter::instruction::CreateToken {
            token_name: "Solana Gold".to_string(),
            token_symbol: "GOLDSOL".to_string(),
            token_uri: "https://example.com/token.json".to_string(),
        }
        .data(),
        token_minter::accounts::CreateTokenAccountConstraints {
            payer: payer.pubkey(),
            program_data: program_data_address(&program_id),
            mint_account: mint_pda,
            metadata_account,
            token_program: token_program_id(),
            token_metadata_program: metadata_program_id(),
            system_program: system_program::ID,
            rent: rent_sysvar_id(),
        }
        .to_account_metas(None),
    );
    send_transaction_from_instructions(&mut svm, vec![create_ix], &[&payer], &payer.pubkey(), None)
        .unwrap();

    // Verify mint created
    let mint_account = svm.get_account(&mint_pda).expect("Mint PDA should exist");
    assert!(!mint_account.data.is_empty());

    // Verify metadata created
    let meta = svm
        .get_account(&metadata_account)
        .expect("Metadata should exist");
    assert!(!meta.data.is_empty());

    // 2. Mint 100 tokens to the payer's ATA. The handler takes minor units.
    svm.expire_blockhash();
    let ata = derive_ata(&payer.pubkey(), &mint_pda);

    let mint_ix = Instruction::new_with_bytes(
        program_id,
        &token_minter::instruction::MintToken {
            amount: to_minor_units(100),
        }
        .data(),
        token_minter::accounts::MintTokenAccountConstraints {
            payer: payer.pubkey(),
            mint_account: mint_pda,
            associated_token_account: ata,
            token_program: token_program_id(),
            associated_token_program: associated_token_program_id(),
            system_program: system_program::ID,
        }
        .to_account_metas(None),
    );
    send_transaction_from_instructions(&mut svm, vec![mint_ix], &[&payer], &payer.pubkey(), None)
        .unwrap();

    // Verify 100 tokens minted (in minor units)
    let balance = get_token_account_balance(&svm, &ata).unwrap();
    assert_eq!(balance, to_minor_units(100), "Should have 100 tokens");
}

/// The mint's address is a program derived address that anyone can work out,
/// and anyone can send SOL to any address. Mallory sends the rent minimum for
/// an empty account to the mint address before the token exists. The System Program's `CreateAccount`
/// refuses an address that already holds lamports, so a `create_token` built
/// on `CreateAccount` alone would fail for good.
#[test]
fn test_create_token_succeeds_when_the_mint_address_already_holds_lamports() {
    let (mut svm, program_id, payer) = setup();
    let (mint_pda, _bump) = Address::find_program_address(&[b"mint"], &program_id);
    let metadata_account = derive_metadata_pda(&mint_pda);

    // Mallory's SOL arrives at the mint address: the smallest balance an
    // address can hold, the rent minimum for an account with no data.
    svm.airdrop(&mint_pda, svm.minimum_balance_for_rent_exemption(0))
        .unwrap();

    let create_ix = Instruction::new_with_bytes(
        program_id,
        &token_minter::instruction::CreateToken {
            token_name: "Solana Gold".to_string(),
            token_symbol: "GOLDSOL".to_string(),
            token_uri: "https://example.com/token.json".to_string(),
        }
        .data(),
        token_minter::accounts::CreateTokenAccountConstraints {
            payer: payer.pubkey(),
            program_data: program_data_address(&program_id),
            mint_account: mint_pda,
            metadata_account,
            token_program: token_program_id(),
            token_metadata_program: metadata_program_id(),
            system_program: system_program::ID,
            rent: rent_sysvar_id(),
        }
        .to_account_metas(None),
    );
    send_transaction_from_instructions(&mut svm, vec![create_ix], &[&payer], &payer.pubkey(), None)
        .expect("create_token should succeed at a prefunded mint address");

    let mint_account = svm.get_account(&mint_pda).expect("mint should exist");
    assert_eq!(mint_account.owner, token_program_id());
    assert_eq!(mint_account.data.len(), 82);
    assert_eq!(
        mint_account.lamports,
        svm.minimum_balance_for_rent_exemption(82),
        "the payer tops the mint up to the rent minimum and no further"
    );
}

/// Maria (`payer`) deployed the program, so she is its upgrade authority.
/// Before she has created the token, Mallory calls `create_token` with a
/// name, symbol and URI of her own. The token can only be created once and
/// its metadata cannot be changed, so if the first caller were accepted,
/// Mallory would name the token for good.
#[test]
fn test_only_the_upgrade_authority_can_create_the_token() {
    let (mut svm, program_id, maria) = setup();
    let mallory = create_wallet(&mut svm, 10_000_000_000).unwrap();
    let (mint_pda, _bump) = Address::find_program_address(&[b"mint"], &program_id);
    let metadata_account = derive_metadata_pda(&mint_pda);

    let create_token_instruction = |payer: &Keypair, name: &str, symbol: &str, uri: &str| {
        Instruction::new_with_bytes(
            program_id,
            &token_minter::instruction::CreateToken {
                token_name: name.to_string(),
                token_symbol: symbol.to_string(),
                token_uri: uri.to_string(),
            }
            .data(),
            token_minter::accounts::CreateTokenAccountConstraints {
                payer: payer.pubkey(),
                program_data: program_data_address(&program_id),
                mint_account: mint_pda,
                metadata_account,
                token_program: token_program_id(),
                token_metadata_program: metadata_program_id(),
                system_program: system_program::ID,
                rent: rent_sysvar_id(),
            }
            .to_account_metas(None),
        )
    };

    let result = send_transaction_from_instructions(
        &mut svm,
        vec![create_token_instruction(
            &mallory,
            "Mallory Coin",
            "MALLORY",
            "https://mallory.example/token.json",
        )],
        &[&mallory],
        &mallory.pubkey(),
        None,
    );
    // v2's `#[error_code]` does not log the variant name, so the failure
    // carries only the custom code: the enum discriminant plus Anchor's 6000
    // offset.
    let not_upgrade_authority = 6000 + TokenMinterError::NotUpgradeAuthority as u32;
    let error = format!("{:?}", result.err().expect("Mallory must be refused"));
    assert!(
        error.contains(&format!("Custom({not_upgrade_authority})")),
        "expected NotUpgradeAuthority, got: {error}"
    );
    assert!(
        svm.get_account(&mint_pda).is_none(),
        "Mallory created the token"
    );

    // Maria creates the token with the name she chose.
    send_transaction_from_instructions(
        &mut svm,
        vec![create_token_instruction(
            &maria,
            "Solana Gold",
            "GOLDSOL",
            "https://example.com/token.json",
        )],
        &[&maria],
        &maria.pubkey(),
        None,
    )
    .unwrap();
    let metadata = svm
        .get_account(&metadata_account)
        .expect("metadata should exist");
    let contains = |needle: &[u8]| metadata.data.windows(needle.len()).any(|w| w == needle);
    assert!(contains(b"Solana Gold"));
    assert!(!contains(b"Mallory Coin"));
}
