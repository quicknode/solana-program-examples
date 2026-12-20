use {
    anchor_lang::{
        solana_program::{instruction::Instruction, pubkey::Pubkey, system_program},
        InstructionData, ToAccountMetas,
    },
    litesvm::LiteSVM,
    solana_keypair::Keypair,
    solana_kite::{create_wallet, send_transaction_from_instructions},
    solana_signer::Signer,
};

/// Anchor's `ConstraintAddress`/`ConstraintHasOne` error for a signer that is
/// not the vault's authority.
const NOT_THE_VAULT_AUTHORITY: u32 = 2001;

const FUND_LAMPORTS: u64 = 1_000_000_000;

fn setup() -> (LiteSVM, Keypair) {
    let program_id = pda_rent_payer::id();
    let mut svm = LiteSVM::new();
    let bytes = include_bytes!("../../../target/deploy/pda_rent_payer.so");
    svm.add_program(program_id, bytes).unwrap();
    let payer = create_wallet(&mut svm, 10_000_000_000).unwrap();
    (svm, payer)
}

fn rent_vault_address() -> Pubkey {
    Pubkey::find_program_address(&[b"rent_vault"], &pda_rent_payer::id()).0
}

fn rent_vault_config_address() -> Pubkey {
    Pubkey::find_program_address(&[b"rent_vault_config"], &pda_rent_payer::id()).0
}

/// `payer` sets up the vault, becomes its authority, and funds it.
fn init_rent_vault_instruction(payer: &Pubkey, fund_lamports: u64) -> Instruction {
    Instruction::new_with_bytes(
        pda_rent_payer::id(),
        &pda_rent_payer::instruction::InitRentVault { fund_lamports }.data(),
        pda_rent_payer::accounts::InitRentVaultAccountConstraints {
            payer: *payer,
            rent_vault: rent_vault_address(),
            rent_vault_config: rent_vault_config_address(),
            system_program: system_program::id(),
        }
        .to_account_metas(None),
    )
}

/// `authority` asks the vault to pay the rent for `new_account`.
fn create_new_account_instruction(authority: &Pubkey, new_account: &Pubkey) -> Instruction {
    Instruction::new_with_bytes(
        pda_rent_payer::id(),
        &pda_rent_payer::instruction::CreateNewAccount {}.data(),
        pda_rent_payer::accounts::CreateNewAccountAccountConstraints {
            authority: *authority,
            new_account: *new_account,
            rent_vault: rent_vault_address(),
            rent_vault_config: rent_vault_config_address(),
            system_program: system_program::id(),
        }
        .to_account_metas(None),
    )
}

#[test]
fn test_init_rent_vault() {
    let (mut svm, payer) = setup();

    send_transaction_from_instructions(
        &mut svm,
        vec![init_rent_vault_instruction(&payer.pubkey(), FUND_LAMPORTS)],
        &[&payer],
        &payer.pubkey(),
        None,
    )
    .unwrap();

    let account = svm
        .get_account(&rent_vault_address())
        .expect("Rent vault should exist");
    assert_eq!(
        account.lamports, FUND_LAMPORTS,
        "Rent vault should have 1 SOL"
    );

    // The config account records the payer as the vault's authority, right
    // after the 8-byte discriminator.
    let config = svm
        .get_account(&rent_vault_config_address())
        .expect("Rent vault config should exist");
    assert_eq!(&config.data[8..40], payer.pubkey().as_ref());
}

#[test]
fn test_create_new_account_from_rent_vault() {
    let (mut svm, payer) = setup();

    send_transaction_from_instructions(
        &mut svm,
        vec![init_rent_vault_instruction(&payer.pubkey(), FUND_LAMPORTS)],
        &[&payer],
        &payer.pubkey(),
        None,
    )
    .unwrap();

    svm.expire_blockhash();

    // Create a new account using the rent vault
    let new_account = Keypair::new();
    send_transaction_from_instructions(
        &mut svm,
        vec![create_new_account_instruction(
            &payer.pubkey(),
            &new_account.pubkey(),
        )],
        &[&payer, &new_account],
        &payer.pubkey(),
        None,
    )
    .unwrap();

    // Verify the new account was created with minimum rent-exempt balance
    let rent_exempt_balance = svm.minimum_balance_for_rent_exemption(0);
    let account = svm
        .get_account(&new_account.pubkey())
        .expect("New account should exist");
    assert_eq!(
        account.lamports, rent_exempt_balance,
        "New account should have rent-exempt balance"
    );
    assert_eq!(
        svm.get_account(&rent_vault_address()).unwrap().lamports,
        FUND_LAMPORTS - rent_exempt_balance,
        "the vault paid the new account's rent"
    );
}

/// Alice sets up and funds the vault. Mallory generates a keypair and asks the
/// vault to pay the rent for it. The new account would be an ordinary System
/// Program account that Mallory's keypair controls, so she could move the
/// lamports straight out and repeat until the vault is empty. Only the vault's
/// authority may spend from it.
#[test]
fn test_create_new_account_refuses_a_wallet_that_is_not_the_vault_authority() {
    let (mut svm, alice) = setup();
    let mallory = create_wallet(&mut svm, 10_000_000_000).unwrap();

    send_transaction_from_instructions(
        &mut svm,
        vec![init_rent_vault_instruction(&alice.pubkey(), FUND_LAMPORTS)],
        &[&alice],
        &alice.pubkey(),
        None,
    )
    .unwrap();

    let mallory_new_account = Keypair::new();
    let result = send_transaction_from_instructions(
        &mut svm,
        vec![create_new_account_instruction(
            &mallory.pubkey(),
            &mallory_new_account.pubkey(),
        )],
        &[&mallory, &mallory_new_account],
        &mallory.pubkey(),
        None,
    );

    let error = format!(
        "{:?}",
        result.expect_err("Mallory is not the vault's authority")
    );
    assert!(
        error.contains(&format!("Custom({NOT_THE_VAULT_AUTHORITY})")),
        "unexpected error: {error}"
    );
    assert!(
        svm.get_account(&mallory_new_account.pubkey()).is_none(),
        "the vault paid for Mallory's account"
    );
    assert_eq!(
        svm.get_account(&rent_vault_address()).unwrap().lamports,
        FUND_LAMPORTS,
        "lamports left the vault"
    );
}

/// The vault is set up once. A second `init_rent_vault` would otherwise let
/// Mallory replace Alice as the authority.
#[test]
fn test_init_rent_vault_cannot_be_called_twice() {
    let (mut svm, alice) = setup();
    let mallory = create_wallet(&mut svm, 10_000_000_000).unwrap();

    send_transaction_from_instructions(
        &mut svm,
        vec![init_rent_vault_instruction(&alice.pubkey(), FUND_LAMPORTS)],
        &[&alice],
        &alice.pubkey(),
        None,
    )
    .unwrap();

    let result = send_transaction_from_instructions(
        &mut svm,
        vec![init_rent_vault_instruction(&mallory.pubkey(), 1)],
        &[&mallory],
        &mallory.pubkey(),
        None,
    );
    assert!(result.is_err(), "the vault config already exists");

    let config = svm.get_account(&rent_vault_config_address()).unwrap();
    assert_eq!(
        &config.data[8..40],
        alice.pubkey().as_ref(),
        "Alice is still the authority"
    );
}
