use {
    crate::{
        cpi::{CreateNewAccountInstruction, InitRentVaultInstruction},
        error::RentVaultError,
        instructions::init_rent_vault::RentVault,
        state::RentVaultConfig,
    },
    quasar_test::prelude::*,
};

// Deterministic addresses keep tests independent of discovery order.
const PAYER: Pubkey = Pubkey::new_from_array([1; 32]);
const NEW_ACCOUNT: Pubkey = Pubkey::new_from_array([2; 32]);
const MALLORY: Pubkey = Pubkey::new_from_array([3; 32]);

const FUND_AMOUNT: u64 = 5_000_000_000; // 5 SOL

const UPGRADEABLE_LOADER_ID: Pubkey =
    Pubkey::from_str_const("BPFLoaderUpgradeab1e11111111111111111111111");

/// The `ProgramData` account the loader keeps for the program.
fn program_data_address() -> Pubkey {
    Pubkey::find_program_address(&[crate::ID.as_ref()], &UPGRADEABLE_LOADER_ID).0
}

/// Install this program's `ProgramData` account naming `upgrade_authority`,
/// as a real deploy by that wallet would. The layout is a 4-byte tag, an
/// 8-byte slot, a 1-byte "has authority" flag, then the authority's address.
fn add_program_data(test: &mut Test, upgrade_authority: Pubkey) {
    let mut data = vec![3, 0, 0, 0];
    data.extend_from_slice(&0u64.to_le_bytes());
    data.push(1);
    data.extend_from_slice(upgrade_authority.as_ref());
    test.set_account(Account::new(
        program_data_address(),
        UPGRADEABLE_LOADER_ID,
        1_000_000_000,
        data,
    ));
}

/// `PAYER` deployed the program, so it is the upgrade authority and the only
/// wallet that can set up the rent vault.
fn init_rent_vault(test: &mut Test, fund_lamports: u64) -> Outcome {
    test.add(Wallet::new().at(PAYER));
    add_program_data(test, PAYER);
    test.send(InitRentVaultInstruction {
        payer: PAYER,
        program_data: program_data_address(),
        fund_lamports,
    })
}

#[quasar_test]
fn init_rent_vault_funds_the_vault_pda(test: &mut Test) {
    let rent_vault = test.derive_pda(RentVault::seeds());

    // The rent-vault PDA and system program are canonical derivations, so
    // the generated instruction only asks for the payer, the `ProgramData`
    // account and the amount.
    init_rent_vault(test, FUND_AMOUNT)
        .succeeds()
        .has_lamports(rent_vault, FUND_AMOUNT);
}

#[quasar_test]
fn create_new_account_is_paid_for_by_the_vault(test: &mut Test) {
    let rent_vault = test.derive_pda(RentVault::seeds());

    // Step 1: fund the rent vault.
    init_rent_vault(test, FUND_AMOUNT).succeeds();

    // Step 2: create a new account funded by the vault. NEW_ACCOUNT stays
    // absent: a missing writable account enters the transaction as an empty
    // system account, which is the "not yet created" signer shape the
    // create_account CPI expects.
    test.send(CreateNewAccountInstruction {
        authority: PAYER,
        new_account: NEW_ACCOUNT,
    })
    .succeeds();

    // Verify the new account was created.
    let new_account = test.account(NEW_ACCOUNT).unwrap();
    assert_eq!(
        new_account.owner,
        system_program::ID,
        "new account should be system-owned"
    );
    assert!(
        new_account.lamports > 0,
        "new account should have rent-exempt lamports"
    );
    assert_eq!(
        new_account.data.len(),
        0,
        "new account should have zero data"
    );

    // Verify the vault paid for it.
    assert_eq!(
        test.lamports(rent_vault),
        FUND_AMOUNT - new_account.lamports,
        "vault should have paid the new account's rent"
    );
}

/// PAYER, the upgrade authority, sets up and funds the vault. Mallory picks an address she holds the
/// keypair for and asks the vault to pay its rent. The new account would be an
/// ordinary System Program account that Mallory controls, so she could move
/// the lamports straight out and repeat until the vault is empty. Only the
/// vault's authority may spend from it.
#[quasar_test]
fn create_new_account_refuses_a_wallet_that_is_not_the_vault_authority(test: &mut Test) {
    test.add(Wallet::new().at(MALLORY));
    let rent_vault = test.derive_pda(RentVault::seeds());

    init_rent_vault(test, FUND_AMOUNT).succeeds();

    test.send(CreateNewAccountInstruction {
        authority: MALLORY,
        new_account: NEW_ACCOUNT,
    })
    .fails_with(quasar_lang::error::QuasarError::HasOneMismatch);

    assert!(
        test.account(NEW_ACCOUNT).is_none(),
        "the vault paid for Mallory's account"
    );
    assert_eq!(
        test.lamports(rent_vault),
        FUND_AMOUNT,
        "lamports left the vault"
    );
}

/// The vault is set up once. A second `init_rent_vault` is refused even from
/// the upgrade authority, so the recorded authority never changes.
#[quasar_test]
fn init_rent_vault_cannot_be_called_twice(test: &mut Test) {
    init_rent_vault(test, FUND_AMOUNT).succeeds();

    test.send(InitRentVaultInstruction {
        payer: PAYER,
        program_data: program_data_address(),
        fund_lamports: 1,
    })
    .fails(ProgramError::AccountAlreadyInitialized);
}

/// Maria (`PAYER`) deployed the program, so she is its upgrade authority.
/// Before she has set up the vault, Mallory calls `init_rent_vault` to become
/// its authority. The vault is set up once, so if the first caller could do
/// it Mallory would own the vault and could take every lamport later sent to
/// it. Only the upgrade authority may set it up.
#[quasar_test]
fn only_the_upgrade_authority_can_set_up_the_rent_vault(test: &mut Test) {
    test.add(Wallet::new().at(PAYER));
    test.add(Wallet::new().at(MALLORY));
    add_program_data(test, PAYER);
    let rent_vault_config = test.derive_pda(RentVaultConfig::seeds());

    test.send(InitRentVaultInstruction {
        payer: MALLORY,
        program_data: program_data_address(),
        fund_lamports: FUND_AMOUNT,
    })
    .fails_with(RentVaultError::NotUpgradeAuthority);
    assert!(
        test.account(rent_vault_config).is_none(),
        "Mallory set up the vault"
    );

    // Maria sets up the vault and is recorded as its authority.
    test.send(InitRentVaultInstruction {
        payer: PAYER,
        program_data: program_data_address(),
        fund_lamports: FUND_AMOUNT,
    })
    .succeeds();
    assert_eq!(
        test.read::<RentVaultConfig>(rent_vault_config).authority,
        PAYER
    );
}
