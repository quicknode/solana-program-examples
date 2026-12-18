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

fn token_program_id() -> Pubkey {
    "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA"
        .parse()
        .unwrap()
}

fn ata_program_id() -> Pubkey {
    "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL"
        .parse()
        .unwrap()
}

fn metadata_program_id() -> Pubkey {
    "metaqbxxUerdq28cj1RbAWkYQm3ybzjb6a8bt518x1s"
        .parse()
        .unwrap()
}

fn instructions_sysvar_id() -> Pubkey {
    "Sysvar1nstructions1111111111111111111111111"
        .parse()
        .unwrap()
}

fn derive_ata(wallet: &Pubkey, mint: &Pubkey) -> Pubkey {
    let (ata, _bump) = Pubkey::find_program_address(
        &[wallet.as_ref(), token_program_id().as_ref(), mint.as_ref()],
        &ata_program_id(),
    );
    ata
}

fn derive_metadata_pda(mint: &Pubkey) -> Pubkey {
    let metadata_pid = metadata_program_id();
    let (pda, _bump) = Pubkey::find_program_address(
        &[b"metadata", metadata_pid.as_ref(), mint.as_ref()],
        &metadata_pid,
    );
    pda
}

fn derive_edition_pda(mint: &Pubkey) -> Pubkey {
    let metadata_pid = metadata_program_id();
    let (pda, _bump) = Pubkey::find_program_address(
        &[
            b"metadata",
            metadata_pid.as_ref(),
            mint.as_ref(),
            b"edition",
        ],
        &metadata_pid,
    );
    pda
}

/// The program's record of who created a collection.
fn derive_collection_pda(collection_mint: &Pubkey) -> Pubkey {
    let (pda, _) =
        Pubkey::find_program_address(&[b"collection", collection_mint.as_ref()], &mint_nft::id());
    pda
}

/// Returns true if `haystack` contains `needle` anywhere. Used to check that
/// caller-supplied metadata strings landed in the Metaplex metadata account
/// without fully deserializing the Metaplex layout.
fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

fn setup() -> (LiteSVM, Pubkey, Keypair) {
    let program_id = mint_nft::id();
    let mut svm = LiteSVM::new();

    let program_bytes = include_bytes!("../../../target/deploy/mint_nft.so");
    svm.add_program(program_id, program_bytes).unwrap();

    let metadata_bytes = include_bytes!("../../../tests/fixtures/mpl_token_metadata.so");
    svm.add_program(metadata_program_id(), metadata_bytes)
        .unwrap();

    let payer = create_wallet(&mut svm, 10_000_000_000).unwrap();
    (svm, program_id, payer)
}

#[test]
fn test_create_collection() {
    let (mut svm, program_id, payer) = setup();
    let collection_keypair = Keypair::new();

    let (mint_authority, _) = Pubkey::find_program_address(&[b"authority"], &program_id);

    let metadata = derive_metadata_pda(&collection_keypair.pubkey());
    let master_edition = derive_edition_pda(&collection_keypair.pubkey());
    let destination = derive_ata(&payer.pubkey(), &collection_keypair.pubkey());

    let instruction = Instruction::new_with_bytes(
        program_id,
        &mint_nft::instruction::CreateCollection {
            name: "Example Collection".to_string(),
            symbol: "EXCO".to_string(),
            uri: "https://example.com/collection.json".to_string(),
        }
        .data(),
        mint_nft::accounts::CreateCollectionAccountConstraints {
            user: payer.pubkey(),
            mint: collection_keypair.pubkey(),
            collection: derive_collection_pda(&collection_keypair.pubkey()),
            mint_authority,
            metadata,
            master_edition,
            destination,
            system_program: system_program::id(),
            token_program: token_program_id(),
            associated_token_program: ata_program_id(),
            token_metadata_program: metadata_program_id(),
        }
        .to_account_metas(None),
    );

    send_transaction_from_instructions(
        &mut svm,
        vec![instruction],
        &[&payer, &collection_keypair],
        &payer.pubkey(),
        None,
    )
    .unwrap();

    // Verify collection mint exists
    let mint_account = svm
        .get_account(&collection_keypair.pubkey())
        .expect("Collection mint should exist");
    assert!(!mint_account.data.is_empty());

    // Verify metadata exists and carries the caller-supplied name
    let meta_account = svm.get_account(&metadata).expect("Metadata should exist");
    assert!(!meta_account.data.is_empty());
    assert!(
        contains_bytes(&meta_account.data, b"Example Collection"),
        "Metadata should contain the caller-supplied collection name"
    );

    // Verify master edition exists
    let edition_account = svm
        .get_account(&master_edition)
        .expect("Master edition should exist");
    assert!(!edition_account.data.is_empty());

    // Verify 1 token was minted to destination
    let balance = get_token_account_balance(&svm, &destination).unwrap();
    assert_eq!(balance, 1, "Should have 1 collection token");
}

#[test]
fn test_mint_nft_to_collection() {
    let (mut svm, program_id, payer) = setup();

    let (mint_authority, _) = Pubkey::find_program_address(&[b"authority"], &program_id);

    // Step 1: Create the collection
    let collection_keypair = Keypair::new();
    let collection_metadata = derive_metadata_pda(&collection_keypair.pubkey());
    let collection_master_edition = derive_edition_pda(&collection_keypair.pubkey());
    let collection_destination = derive_ata(&payer.pubkey(), &collection_keypair.pubkey());

    let create_collection_ix = Instruction::new_with_bytes(
        program_id,
        &mint_nft::instruction::CreateCollection {
            name: "Example Collection".to_string(),
            symbol: "EXCO".to_string(),
            uri: "https://example.com/collection.json".to_string(),
        }
        .data(),
        mint_nft::accounts::CreateCollectionAccountConstraints {
            user: payer.pubkey(),
            mint: collection_keypair.pubkey(),
            collection: derive_collection_pda(&collection_keypair.pubkey()),
            mint_authority,
            metadata: collection_metadata,
            master_edition: collection_master_edition,
            destination: collection_destination,
            system_program: system_program::id(),
            token_program: token_program_id(),
            associated_token_program: ata_program_id(),
            token_metadata_program: metadata_program_id(),
        }
        .to_account_metas(None),
    );

    send_transaction_from_instructions(
        &mut svm,
        vec![create_collection_ix],
        &[&payer, &collection_keypair],
        &payer.pubkey(),
        None,
    )
    .unwrap();

    // Step 2: Mint an NFT into the collection
    svm.expire_blockhash();
    let nft_keypair = Keypair::new();
    let nft_metadata = derive_metadata_pda(&nft_keypair.pubkey());
    let nft_master_edition = derive_edition_pda(&nft_keypair.pubkey());
    let nft_destination = derive_ata(&payer.pubkey(), &nft_keypair.pubkey());

    let mint_nft_ix = Instruction::new_with_bytes(
        program_id,
        &mint_nft::instruction::MintNft {
            name: "Example NFT #1".to_string(),
            symbol: "EXNFT".to_string(),
            uri: "https://example.com/nft-1.json".to_string(),
        }
        .data(),
        mint_nft::accounts::MintNftAccountConstraints {
            owner: payer.pubkey(),
            mint: nft_keypair.pubkey(),
            destination: nft_destination,
            metadata: nft_metadata,
            master_edition: nft_master_edition,
            mint_authority,
            collection_mint: collection_keypair.pubkey(),
            system_program: system_program::id(),
            token_program: token_program_id(),
            associated_token_program: ata_program_id(),
            token_metadata_program: metadata_program_id(),
        }
        .to_account_metas(None),
    );

    send_transaction_from_instructions(
        &mut svm,
        vec![mint_nft_ix],
        &[&payer, &nft_keypair],
        &payer.pubkey(),
        None,
    )
    .unwrap();

    // Verify NFT was minted
    let balance = get_token_account_balance(&svm, &nft_destination).unwrap();
    assert_eq!(balance, 1, "Should have 1 NFT");

    // Verify NFT metadata exists and carries the caller-supplied name
    let nft_meta = svm
        .get_account(&nft_metadata)
        .expect("NFT metadata should exist");
    assert!(!nft_meta.data.is_empty());
    assert!(
        contains_bytes(&nft_meta.data, b"Example NFT #1"),
        "Metadata should contain the caller-supplied NFT name"
    );
}

#[test]
fn test_verify_collection() {
    let (mut svm, program_id, payer) = setup();

    let (mint_authority, _) = Pubkey::find_program_address(&[b"authority"], &program_id);

    // Step 1: Create collection
    let collection_keypair = Keypair::new();
    let collection_metadata = derive_metadata_pda(&collection_keypair.pubkey());
    let collection_master_edition = derive_edition_pda(&collection_keypair.pubkey());
    let collection_destination = derive_ata(&payer.pubkey(), &collection_keypair.pubkey());

    let create_collection_ix = Instruction::new_with_bytes(
        program_id,
        &mint_nft::instruction::CreateCollection {
            name: "Example Collection".to_string(),
            symbol: "EXCO".to_string(),
            uri: "https://example.com/collection.json".to_string(),
        }
        .data(),
        mint_nft::accounts::CreateCollectionAccountConstraints {
            user: payer.pubkey(),
            mint: collection_keypair.pubkey(),
            collection: derive_collection_pda(&collection_keypair.pubkey()),
            mint_authority,
            metadata: collection_metadata,
            master_edition: collection_master_edition,
            destination: collection_destination,
            system_program: system_program::id(),
            token_program: token_program_id(),
            associated_token_program: ata_program_id(),
            token_metadata_program: metadata_program_id(),
        }
        .to_account_metas(None),
    );

    send_transaction_from_instructions(
        &mut svm,
        vec![create_collection_ix],
        &[&payer, &collection_keypair],
        &payer.pubkey(),
        None,
    )
    .unwrap();

    // Step 2: Mint NFT
    svm.expire_blockhash();
    let nft_keypair = Keypair::new();
    let nft_metadata = derive_metadata_pda(&nft_keypair.pubkey());
    let nft_master_edition = derive_edition_pda(&nft_keypair.pubkey());
    let nft_destination = derive_ata(&payer.pubkey(), &nft_keypair.pubkey());

    let mint_nft_ix = Instruction::new_with_bytes(
        program_id,
        &mint_nft::instruction::MintNft {
            name: "Example NFT #1".to_string(),
            symbol: "EXNFT".to_string(),
            uri: "https://example.com/nft-1.json".to_string(),
        }
        .data(),
        mint_nft::accounts::MintNftAccountConstraints {
            owner: payer.pubkey(),
            mint: nft_keypair.pubkey(),
            destination: nft_destination,
            metadata: nft_metadata,
            master_edition: nft_master_edition,
            mint_authority,
            collection_mint: collection_keypair.pubkey(),
            system_program: system_program::id(),
            token_program: token_program_id(),
            associated_token_program: ata_program_id(),
            token_metadata_program: metadata_program_id(),
        }
        .to_account_metas(None),
    );

    send_transaction_from_instructions(
        &mut svm,
        vec![mint_nft_ix],
        &[&payer, &nft_keypair],
        &payer.pubkey(),
        None,
    )
    .unwrap();

    // Step 3: Verify collection
    svm.expire_blockhash();
    let verify_ix = Instruction::new_with_bytes(
        program_id,
        &mint_nft::instruction::VerifyCollection {}.data(),
        mint_nft::accounts::VerifyCollectionMintAccountConstraints {
            authority: payer.pubkey(),
            collection: derive_collection_pda(&collection_keypair.pubkey()),
            metadata: nft_metadata,
            mint: nft_keypair.pubkey(),
            mint_authority,
            collection_mint: collection_keypair.pubkey(),
            collection_metadata,
            collection_master_edition,
            system_program: system_program::id(),
            sysvar_instruction: instructions_sysvar_id(),
            token_metadata_program: metadata_program_id(),
        }
        .to_account_metas(None),
    );

    send_transaction_from_instructions(&mut svm, vec![verify_ix], &[&payer], &payer.pubkey(), None)
        .unwrap();

    // Verify the metadata still exists after verification
    let nft_meta = svm
        .get_account(&nft_metadata)
        .expect("NFT metadata should still exist after verification");
    assert!(!nft_meta.data.is_empty());
}

// ---------------------------------------------------------------------------
// Only the wallet that created a collection may verify NFTs into it.
// ---------------------------------------------------------------------------

/// `Metadata.collection` is the last-but-two optional field of a Metaplex
/// metadata account: `Some` (1), then the `verified` flag, then the
/// collection mint. Finding the mint and reading the byte before it avoids
/// deserializing the whole layout.
fn collection_is_verified(svm: &LiteSVM, nft_metadata: &Pubkey, collection_mint: &Pubkey) -> bool {
    let data = svm.get_account(nft_metadata).unwrap().data;
    let needle = collection_mint.as_ref();
    let position = data
        .windows(needle.len())
        .position(|window| window == needle)
        .expect("the NFT's metadata names the collection");
    data[position - 1] == 1
}

fn create_collection(svm: &mut LiteSVM, creator: &Keypair) -> Pubkey {
    let program_id = mint_nft::id();
    let (mint_authority, _) = Pubkey::find_program_address(&[b"authority"], &program_id);
    let collection_keypair = Keypair::new();
    let collection_mint = collection_keypair.pubkey();

    let instruction = Instruction::new_with_bytes(
        program_id,
        &mint_nft::instruction::CreateCollection {
            name: "Example Collection".to_string(),
            symbol: "EXCO".to_string(),
            uri: "https://example.com/collection.json".to_string(),
        }
        .data(),
        mint_nft::accounts::CreateCollectionAccountConstraints {
            user: creator.pubkey(),
            mint: collection_mint,
            collection: derive_collection_pda(&collection_mint),
            mint_authority,
            metadata: derive_metadata_pda(&collection_mint),
            master_edition: derive_edition_pda(&collection_mint),
            destination: derive_ata(&creator.pubkey(), &collection_mint),
            system_program: system_program::id(),
            token_program: token_program_id(),
            associated_token_program: ata_program_id(),
            token_metadata_program: metadata_program_id(),
        }
        .to_account_metas(None),
    );
    send_transaction_from_instructions(
        svm,
        vec![instruction],
        &[creator, &collection_keypair],
        &creator.pubkey(),
        None,
    )
    .unwrap();
    svm.expire_blockhash();
    collection_mint
}

/// Mint an NFT that names `collection_mint` as its collection. Anyone may do
/// this: the reference starts unverified.
fn mint_nft_naming_collection(
    svm: &mut LiteSVM,
    owner: &Keypair,
    collection_mint: &Pubkey,
) -> Pubkey {
    let program_id = mint_nft::id();
    let (mint_authority, _) = Pubkey::find_program_address(&[b"authority"], &program_id);
    let nft_keypair = Keypair::new();
    let nft_mint = nft_keypair.pubkey();

    let instruction = Instruction::new_with_bytes(
        program_id,
        &mint_nft::instruction::MintNft {
            name: "Example NFT #1".to_string(),
            symbol: "EXNFT".to_string(),
            uri: "https://example.com/nft-1.json".to_string(),
        }
        .data(),
        mint_nft::accounts::MintNftAccountConstraints {
            owner: owner.pubkey(),
            mint: nft_mint,
            destination: derive_ata(&owner.pubkey(), &nft_mint),
            metadata: derive_metadata_pda(&nft_mint),
            master_edition: derive_edition_pda(&nft_mint),
            mint_authority,
            collection_mint: *collection_mint,
            system_program: system_program::id(),
            token_program: token_program_id(),
            associated_token_program: ata_program_id(),
            token_metadata_program: metadata_program_id(),
        }
        .to_account_metas(None),
    );
    send_transaction_from_instructions(
        svm,
        vec![instruction],
        &[owner, &nft_keypair],
        &owner.pubkey(),
        None,
    )
    .unwrap();
    svm.expire_blockhash();
    nft_mint
}

fn verify_collection_instruction(
    signer: &Pubkey,
    nft_mint: &Pubkey,
    collection_mint: &Pubkey,
) -> Instruction {
    let program_id = mint_nft::id();
    let (mint_authority, _) = Pubkey::find_program_address(&[b"authority"], &program_id);
    Instruction::new_with_bytes(
        program_id,
        &mint_nft::instruction::VerifyCollection {}.data(),
        mint_nft::accounts::VerifyCollectionMintAccountConstraints {
            authority: *signer,
            collection: derive_collection_pda(collection_mint),
            metadata: derive_metadata_pda(nft_mint),
            mint: *nft_mint,
            mint_authority,
            collection_mint: *collection_mint,
            collection_metadata: derive_metadata_pda(collection_mint),
            collection_master_edition: derive_edition_pda(collection_mint),
            system_program: system_program::id(),
            sysvar_instruction: instructions_sysvar_id(),
            token_metadata_program: metadata_program_id(),
        }
        .to_account_metas(None),
    )
}

/// Alice creates a collection. Mallory mints her own NFT that names Alice's
/// collection, then asks the program to verify it. The program's shared
/// `authority` account is the update authority of every collection, so
/// without a check on the caller it would sign the verification and
/// Mallory's NFT would carry the verified flag of a collection she has no
/// part in.
#[test]
fn test_verify_collection_refuses_a_wallet_that_did_not_create_the_collection() {
    let (mut svm, _program_id, alice) = setup();
    let mallory = create_wallet(&mut svm, 10_000_000_000).unwrap();

    let alice_collection = create_collection(&mut svm, &alice);
    let mallory_nft = mint_nft_naming_collection(&mut svm, &mallory, &alice_collection);

    let result = send_transaction_from_instructions(
        &mut svm,
        vec![verify_collection_instruction(
            &mallory.pubkey(),
            &mallory_nft,
            &alice_collection,
        )],
        &[&mallory],
        &mallory.pubkey(),
        None,
    );

    // Anchor v2 reports a failed `address` constraint as ConstraintPubkey (2012).
    let error = format!(
        "{:?}",
        result.expect_err("Mallory did not create the collection")
    );
    let expected = u32::from(anchor_lang::error::ErrorCode::ConstraintHasOne);
    assert!(
        error.contains(&format!("Custom({expected})")),
        "unexpected error: {error}"
    );
    assert!(
        !collection_is_verified(&svm, &derive_metadata_pda(&mallory_nft), &alice_collection),
        "Mallory's NFT is a verified member of Alice's collection"
    );

    // Alice can verify it if she chooses to.
    svm.expire_blockhash();
    send_transaction_from_instructions(
        &mut svm,
        vec![verify_collection_instruction(
            &alice.pubkey(),
            &mallory_nft,
            &alice_collection,
        )],
        &[&alice],
        &alice.pubkey(),
        None,
    )
    .unwrap();
    assert!(collection_is_verified(
        &svm,
        &derive_metadata_pda(&mallory_nft),
        &alice_collection
    ));
}
