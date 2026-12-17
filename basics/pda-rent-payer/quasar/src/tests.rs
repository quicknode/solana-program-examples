use {
    crate::{
        cpi::{CreateNewAccountInstruction, InitRentVaultInstruction},
        instructions::init_rent_vault::RentVault,
    },
    quasar_test::prelude::*,
};

// Deterministic addresses keep tests independent of discovery order.
const PAYER: Pubkey = Pubkey::new_from_array([1; 32]);
const NEW_ACCOUNT: Pubkey = Pubkey::new_from_array([2; 32]);
const MALLORY: Pubkey = Pubkey::new_from_array([3; 32]);

const FUND_AMOUNT: u64 = 5_000_000_000; // 5 SOL

#[quasar_test]
fn init_rent_vault_funds_the_vault_pda(test: &mut Test) {
    test.add(Wallet::new().at(PAYER));
    let rent_vault = test.derive_pda(RentVault::seeds());

    // The rent-vault PDA and system program are canonical derivations, so
    // the generated instruction only asks for the payer and the amount.
    test.send(InitRentVaultInstruction {
        payer: PAYER,
        fund_lamports: FUND_AMOUNT,
    })
    .succeeds()
    .has_lamports(rent_vault, FUND_AMOUNT);
}

#[quasar_test]
fn create_new_account_is_paid_for_by_the_vault(test: &mut Test) {
    test.add(Wallet::new().at(PAYER));
    let rent_vault = test.derive_pda(RentVault::seeds());

    // Step 1: fund the rent vault.
    test.send(InitRentVaultInstruction {
        payer: PAYER,
        fund_lamports: FUND_AMOUNT,
    })
    .succeeds();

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

/// PAYER sets up and funds the vault. Mallory picks an address she holds the
/// keypair for and asks the vault to pay its rent. The new account would be an
/// ordinary System Program account that Mallory controls, so she could move
/// the lamports straight out and repeat until the vault is empty. Only the
/// vault's authority may spend from it.
#[quasar_test]
fn create_new_account_refuses_a_wallet_that_is_not_the_vault_authority(test: &mut Test) {
    test.add(Wallet::new().at(PAYER));
    test.add(Wallet::new().at(MALLORY));
    let rent_vault = test.derive_pda(RentVault::seeds());

    test.send(InitRentVaultInstruction {
        payer: PAYER,
        fund_lamports: FUND_AMOUNT,
    })
    .succeeds();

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

/// The vault is set up once. A second `init_rent_vault` would otherwise let
/// Mallory replace PAYER as the authority.
#[quasar_test]
fn init_rent_vault_cannot_be_called_twice(test: &mut Test) {
    test.add(Wallet::new().at(PAYER));
    test.add(Wallet::new().at(MALLORY));

    test.send(InitRentVaultInstruction {
        payer: PAYER,
        fund_lamports: FUND_AMOUNT,
    })
    .succeeds();

    test.send(InitRentVaultInstruction {
        payer: MALLORY,
        fund_lamports: 1,
    })
    .fails(ProgramError::AccountAlreadyInitialized);

    // PAYER is still the authority.
    test.send(CreateNewAccountInstruction {
        authority: PAYER,
        new_account: NEW_ACCOUNT,
    })
    .succeeds();
}
