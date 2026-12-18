//! Integration tests, ported from the Anchor twin's LiteSVM suite.
//!
//! The SVM loads this program, the SPL Token program, and the Metaplex Token
//! Metadata fixture shared with the Anchor twin
//! (`../anchor/tests/fixtures/mpl_token_metadata.so`), then exercises the
//! full collection lifecycle: create_collection, mint_nft, verify_collection.

use {
    quasar_lang::{Address, error::Error, wrapper::ProgramId},
    quasar_metadata::{
        MetadataProgram,
        pda::{master_edition_address, metadata_address},
    },
    quasar_nft_operations::{ID, MetadataArgs, MintAuthorityPda, state::Collection},
    quasar_spl::token::Token,
    quasar_test::{Outcome, Test},
    solana_program_pack::Pack,
    spl_token_interface::state::{Account as TokenAccount, Mint},
};

// Deterministic addresses keep tests independent of discovery order.
const SYSTEM: Address = Address::new_from_array([0; 32]);
const PAYER: Address = Address::new_from_array([1; 32]);
const COLLECTION_MINT: Address = Address::new_from_array([2; 32]);
const COLLECTION_DESTINATION: Address = Address::new_from_array([3; 32]);
const NFT_MINT: Address = Address::new_from_array([4; 32]);
const NFT_DESTINATION: Address = Address::new_from_array([5; 32]);
const RENT: Address = Address::from_str_const("SysvarRent111111111111111111111111111111111");

const COLLECTION_NAME: &str = "Quasar Collection";
const COLLECTION_SYMBOL: &str = "QCOL";
const COLLECTION_URI: &str = "https://example.com/collection.json";
const NFT_NAME: &str = "Quasar NFT #1";
const NFT_SYMBOL: &str = "QNFT";
const NFT_URI: &str = "https://example.com/nft-1.json";

fn derive_metadata_pda(mint: &Address) -> Address {
    metadata_address(mint).unwrap().0
}

fn derive_edition_pda(mint: &Address) -> Address {
    master_edition_address(mint).unwrap().0
}

fn collection_pda(mint: &Address) -> Address {
    Collection::seeds(mint).canonical(&ID).unwrap().0
}

fn authority_pda() -> Address {
    MintAuthorityPda::seeds().canonical(&ID).unwrap().0
}

/// Returns true if `haystack` contains `needle` anywhere. Used to check that
/// caller-supplied metadata strings landed in the Metaplex metadata account
/// without fully deserializing the Metaplex layout.
fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

fn token_amount(test: &Test, key: &Address) -> u64 {
    TokenAccount::unpack(test.data(key))
        .expect("a token account")
        .amount
}

/// Funds `wallet` and adds, as empty system accounts, the accounts that
/// creating an NFT at `mint` makes.
fn add_wallet_and_new_nft(test: &mut Test, wallet: Address, mint: Address, destination: Address) {
    test.set(wallet, SYSTEM, 100_000_000_000, vec![]);
    for key in [
        mint,
        destination,
        derive_metadata_pda(&mint),
        derive_edition_pda(&mint),
    ] {
        test.set(key, SYSTEM, 0, vec![]);
    }
}

/// The program, SPL Token, the payer, and the Metaplex Token Metadata program
/// fixture (shared with the Anchor twin's LiteSVM suite).
fn base_world() -> Test {
    let mut test = Test::new(ID, "quasar_nft_operations");
    test.add_elf(Token::ID, Test::spl_token_elf());
    let metadata_elf = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../anchor/tests/fixtures/mpl_token_metadata.so"
    ))
    .unwrap();
    test.add_elf(MetadataProgram::ID, &metadata_elf);
    add_wallet_and_new_nft(&mut test, PAYER, COLLECTION_MINT, COLLECTION_DESTINATION);
    test.set(collection_pda(&COLLECTION_MINT), SYSTEM, 0, vec![]);
    test.set(authority_pda(), SYSTEM, 0, vec![]);
    test
}

fn metadata_args(name: &str, symbol: &str, uri: &str) -> MetadataArgs {
    MetadataArgs {
        name: name.try_into().unwrap(),
        symbol: symbol.try_into().unwrap(),
        uri: uri.try_into().unwrap(),
    }
}

fn create_collection(test: &mut Test) -> Outcome {
    let accounts = (
        PAYER,
        COLLECTION_MINT,
        collection_pda(&COLLECTION_MINT),
        authority_pda(),
        derive_metadata_pda(&COLLECTION_MINT),
        derive_edition_pda(&COLLECTION_MINT),
        COLLECTION_DESTINATION,
        SYSTEM,
        Token::ID,
        MetadataProgram::ID,
        RENT,
    );
    test.run(quasar_nft_operations::create_collection::instruction(
        accounts,
        metadata_args(COLLECTION_NAME, COLLECTION_SYMBOL, COLLECTION_URI),
    ))
}

fn mint_nft_as(test: &mut Test, owner: Address, mint: Address, destination: Address) -> Outcome {
    let accounts = (
        owner,
        mint,
        destination,
        derive_metadata_pda(&mint),
        derive_edition_pda(&mint),
        authority_pda(),
        COLLECTION_MINT,
        SYSTEM,
        Token::ID,
        MetadataProgram::ID,
        RENT,
    );
    test.run(quasar_nft_operations::mint_nft::instruction(
        accounts,
        metadata_args(NFT_NAME, NFT_SYMBOL, NFT_URI),
    ))
}

fn mint_nft(test: &mut Test) -> Outcome {
    add_wallet_and_new_nft(test, PAYER, NFT_MINT, NFT_DESTINATION);
    mint_nft_as(test, PAYER, NFT_MINT, NFT_DESTINATION)
}

fn verify_collection(test: &mut Test, authority: Address, nft_mint: Address) -> Outcome {
    let accounts = (
        authority,
        collection_pda(&COLLECTION_MINT),
        derive_metadata_pda(&nft_mint),
        authority_pda(),
        COLLECTION_MINT,
        derive_metadata_pda(&COLLECTION_MINT),
        derive_edition_pda(&COLLECTION_MINT),
        MetadataProgram::ID,
    );
    test.run(quasar_nft_operations::verify_collection::instruction(
        accounts,
        (),
    ))
}

#[test]
fn create_collection_mints_the_collection_nft() {
    let mut test = base_world();

    create_collection(&mut test).succeeds();
    // The collection mint exists and 1 token was minted to the destination.
    assert_eq!(Mint::unpack(test.data(&COLLECTION_MINT)).unwrap().supply, 1);
    assert_eq!(token_amount(&test, &COLLECTION_DESTINATION), 1);

    // The metadata account carries the caller-supplied name, and the master
    // edition exists.
    let metadata_account = test.data(&derive_metadata_pda(&COLLECTION_MINT));
    assert!(
        contains_bytes(metadata_account, COLLECTION_NAME.as_bytes()),
        "Metadata should contain the caller-supplied collection name"
    );
    assert!(!test.data(&derive_edition_pda(&COLLECTION_MINT)).is_empty());
}

#[test]
fn mint_nft_references_the_collection_unverified() {
    let mut test = base_world();
    create_collection(&mut test).succeeds();

    // Mint an NFT into the collection. Only the NFT's own accounts are new;
    // the payer, authority PDA, and collection mint persist in the SVM.
    mint_nft(&mut test).succeeds();
    assert_eq!(token_amount(&test, &NFT_DESTINATION), 1);

    let nft_metadata_account = test.data(&derive_metadata_pda(&NFT_MINT));
    assert!(
        contains_bytes(nft_metadata_account, NFT_NAME.as_bytes()),
        "Metadata should contain the caller-supplied NFT name"
    );
    // The metadata carries the (unverified) collection reference.
    assert!(
        contains_bytes(nft_metadata_account, COLLECTION_MINT.as_ref()),
        "Metadata should reference the collection mint"
    );
}

#[test]
fn verify_collection_updates_the_nft_metadata() {
    let mut test = base_world();
    create_collection(&mut test).succeeds();
    mint_nft(&mut test).succeeds();

    let unverified_metadata = test.data(&derive_metadata_pda(&NFT_MINT)).to_vec();

    verify_collection(&mut test, PAYER, NFT_MINT).succeeds();

    // Verification flips the collection's `verified` flag in the NFT's
    // metadata, so the account data must have changed.
    let verified_metadata = test.data(&derive_metadata_pda(&NFT_MINT));
    assert!(
        contains_bytes(verified_metadata, COLLECTION_MINT.as_ref()),
        "Metadata should still reference the collection mint"
    );
    assert_ne!(
        unverified_metadata, verified_metadata,
        "verify_collection should update the NFT metadata"
    );
}

/// PAYER creates a collection. Mallory mints her own NFT that names it, then
/// asks the program to verify it. The program's shared `authority` account is
/// the update authority of every collection, so without a check on the caller
/// it would sign the verification and Mallory's NFT would carry the verified
/// flag of a collection she has no part in.
#[test]
fn verify_collection_refuses_a_wallet_that_did_not_create_the_collection() {
    const MALLORY: Address = Address::new_from_array([9; 32]);
    const MALLORY_NFT_MINT: Address = Address::new_from_array([10; 32]);
    const MALLORY_NFT_DESTINATION: Address = Address::new_from_array([11; 32]);

    let mut test = base_world();
    create_collection(&mut test).succeeds();

    add_wallet_and_new_nft(
        &mut test,
        MALLORY,
        MALLORY_NFT_MINT,
        MALLORY_NFT_DESTINATION,
    );
    mint_nft_as(
        &mut test,
        MALLORY,
        MALLORY_NFT_MINT,
        MALLORY_NFT_DESTINATION,
    )
    .succeeds();
    let unverified_metadata = test.data(&derive_metadata_pda(&MALLORY_NFT_MINT)).to_vec();

    verify_collection(&mut test, MALLORY, MALLORY_NFT_MINT).fails(Error::HasOne);

    assert_eq!(
        test.data(&derive_metadata_pda(&MALLORY_NFT_MINT)),
        unverified_metadata,
        "Mallory's NFT is a verified member of a collection she did not create"
    );
}
