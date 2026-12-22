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

/// `RentVaultError::NotUpgradeAuthority`: the enum discriminant plus Anchor's
/// 6000 offset for a program's own errors.
const NOT_UPGRADE_AUTHORITY: u32 =
    pda_rent_payer::errors::RentVaultError::NotUpgradeAuthority as u32 + 6000;

const FUND_LAMPORTS: u64 = 1_000_000_000;

fn setup() -> (LiteSVM, Keypair) {
    let program_id = pda_rent_payer::id();
    let mut svm = LiteSVM::new();
    let bytes = include_bytes!("../../../target/deploy/pda_rent_payer.so");
    svm.add_program(program_id, bytes).unwrap();
    // `payer` deployed the program, so it is the upgrade authority and the
    // only wallet that can set up the rent vault.
    let payer = create_wallet(&mut svm, 10_000_000_000).unwrap();
    set_upgrade_authority(&mut svm, &payer.pubkey());
    (svm, payer)
}

/// The `ProgramData` account the loader keeps for the program.
fn program_data_address() -> Pubkey {
    let loader: Pubkey = "BPFLoaderUpgradeab1e11111111111111111111111"
        .parse()
        .unwrap();
    Pubkey::find_program_address(&[pda_rent_payer::id().as_ref()], &loader).0
}

/// LiteSVM deploys programs with no upgrade authority. This writes
/// `upgrade_authority` into the program's `ProgramData` account, as a real
/// deploy by that wallet would. The layout is a 4-byte tag, an 8-byte slot, a
/// 1-byte "has authority" flag, then the authority's address.
fn set_upgrade_authority(svm: &mut LiteSVM, upgrade_authority: &Pubkey) {
    let program_data = program_data_address();
    let mut account = svm
        .get_account(&program_data)
        .expect("LiteSVM creates the ProgramData account");
    account.data[12] = 1;
    account.data[13..45].copy_from_slice(upgrade_authority.as_ref());
    svm.set_account(program_data, account).unwrap();
}

fn rent_vault_address() -> Pubkey {
    Pubkey::find_program_address(&[b"rent_vault"], &pda_rent_payer::id()).0
}

fn rent_vault_config_address() -> Pubkey {
    Pubkey::find_program_address(&[b"rent_vault_config"], &pda_rent_payer::id()).0
}

/// `payer` sets up the vault, becomes its authority, and funds it. `payer`
/// must be the program's upgrade authority.
fn init_rent_vault_instruction(payer: &Pubkey, fund_lamports: u64) -> Instruction {
    Instruction::new_with_bytes(
        pda_rent_payer::id(),
        &pda_rent_payer::instruction::InitRentVault { fund_lamports }.data(),
        pda_rent_payer::accounts::InitRentVaultAccountConstraints {
            payer: *payer,
            rent_vault: rent_vault_address(),
            rent_vault_config: rent_vault_config_address(),
            program_data: program_data_address(),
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

/// Alice, the upgrade authority, sets up and funds the vault. Mallory generates a keypair and asks the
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

/// The vault is set up once. A second `init_rent_vault` is refused even from
/// the upgrade authority, so the recorded authority never changes.
#[test]
fn test_init_rent_vault_cannot_be_called_twice() {
    let (mut svm, alice) = setup();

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
        vec![init_rent_vault_instruction(&alice.pubkey(), 1)],
        &[&alice],
        &alice.pubkey(),
        None,
    );
    assert!(result.is_err(), "the vault config already exists");
    assert_eq!(
        svm.get_account(&rent_vault_address()).unwrap().lamports,
        FUND_LAMPORTS,
        "the second call funded the vault"
    );
}

/// Maria deployed the program, so she is its upgrade authority. Before she has
/// set up the vault, Mallory calls `init_rent_vault` to become its authority.
/// The vault is set up once, so if the first caller could do it Mallory would
/// own the vault and could take every lamport later sent to it. Only the
/// upgrade authority may set it up.
#[test]
fn test_only_the_upgrade_authority_can_set_up_the_rent_vault() {
    let (mut svm, maria) = setup();
    let mallory = create_wallet(&mut svm, 10_000_000_000).unwrap();

    let result = send_transaction_from_instructions(
        &mut svm,
        vec![init_rent_vault_instruction(
            &mallory.pubkey(),
            FUND_LAMPORTS,
        )],
        &[&mallory],
        &mallory.pubkey(),
        None,
    );
    let error = format!(
        "{:?}",
        result.expect_err("Mallory is not the upgrade authority")
    );
    assert!(
        error.contains(&format!("Custom({NOT_UPGRADE_AUTHORITY})")),
        "unexpected error: {error}"
    );
    assert!(
        svm.get_account(&rent_vault_config_address()).is_none(),
        "Mallory set up the vault"
    );

    // Maria sets up the vault and is recorded as its authority.
    send_transaction_from_instructions(
        &mut svm,
        vec![init_rent_vault_instruction(&maria.pubkey(), FUND_LAMPORTS)],
        &[&maria],
        &maria.pubkey(),
        None,
    )
    .unwrap();
    let config = svm.get_account(&rent_vault_config_address()).unwrap();
    assert_eq!(&config.data[8..40], maria.pubkey().as_ref());
}
