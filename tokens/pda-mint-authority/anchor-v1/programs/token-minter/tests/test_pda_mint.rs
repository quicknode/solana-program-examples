use {
    anchor_lang::{
        solana_program::{instruction::Instruction, pubkey::Pubkey, system_program},
        InstructionData, ToAccountMetas,
    },
    litesvm::LiteSVM,
    solana_keypair::Keypair,
    solana_kite::{create_wallet, get_token_account_balance, send_transaction_from_instructions},
    solana_signer::Signer,
};

/// Decimals configured by the program's `mint::decimals` constraint in
/// `CreateTokenAccountConstraints`.
const MINT_DECIMALS: u32 = 9;

/// Converts a whole-token (major unit) count to minor units, the form the
/// program's `mint_token` handler takes amounts in.
fn to_minor_units(major_units: u64) -> u64 {
    major_units.checked_mul(10u64.pow(MINT_DECIMALS)).unwrap()
}

fn metadata_program_id() -> Pubkey {
    "metaqbxxUerdq28cj1RbAWkYQm3ybzjb6a8bt518x1s"
        .parse()
        .unwrap()
}

fn token_program_id() -> Pubkey {
    "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA"
        .parse()
        .unwrap()
}

fn associated_token_program_id() -> Pubkey {
    "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL"
        .parse()
        .unwrap()
}

fn rent_sysvar_id() -> Pubkey {
    "SysvarRent111111111111111111111111111111111"
        .parse()
        .unwrap()
}

fn derive_metadata_pda(mint: &Pubkey) -> Pubkey {
    let metadata_pid = metadata_program_id();
    let (pda, _bump) = Pubkey::find_program_address(
        &[b"metadata", metadata_pid.as_ref(), mint.as_ref()],
        &metadata_pid,
    );
    pda
}

fn derive_ata(wallet: &Pubkey, mint: &Pubkey) -> Pubkey {
    let (ata, _bump) = Pubkey::find_program_address(
        &[wallet.as_ref(), token_program_id().as_ref(), mint.as_ref()],
        &associated_token_program_id(),
    );
    ata
}

fn setup() -> (LiteSVM, Pubkey, Keypair) {
    let program_id = token_minter::id();
    let mut svm = LiteSVM::new();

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
fn program_data_address(program_id: &Pubkey) -> Pubkey {
    let loader: Pubkey = "BPFLoaderUpgradeab1e11111111111111111111111"
        .parse()
        .unwrap();
    Pubkey::find_program_address(&[program_id.as_ref()], &loader).0
}

/// LiteSVM deploys programs with no upgrade authority. This writes
/// `upgrade_authority` into the program's `ProgramData` account, as a real
/// deploy by that wallet would. The layout is a 4-byte tag, an 8-byte slot, a
/// 1-byte "has authority" flag, then the authority's address.
fn set_upgrade_authority(svm: &mut LiteSVM, program_id: &Pubkey, upgrade_authority: &Pubkey) {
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
    let (mint_pda, _bump) = Pubkey::find_program_address(&[b"mint"], &program_id);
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
            system_program: system_program::id(),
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
            system_program: system_program::id(),
        }
        .to_account_metas(None),
    );
    send_transaction_from_instructions(&mut svm, vec![mint_ix], &[&payer], &payer.pubkey(), None)
        .unwrap();

    // Verify 100 tokens minted (in minor units)
    let balance = get_token_account_balance(&svm, &ata).unwrap();
    assert_eq!(balance, to_minor_units(100), "Should have 100 tokens");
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
    let (mint_pda, _bump) = Pubkey::find_program_address(&[b"mint"], &program_id);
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
                system_program: system_program::id(),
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
    let error = format!("{:?}", result.err().expect("Mallory must be refused"));
    assert!(
        error.contains("NotUpgradeAuthority"),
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
