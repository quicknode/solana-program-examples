use {
    anchor_lang::{
        solana_program::{instruction::Instruction, system_program},
        InstructionData, ToAccountMetas,
    },
    litesvm::LiteSVM,
    solana_keypair::Keypair,
    solana_kite::{create_wallet, send_transaction_from_instructions},
    solana_signer::Signer,
};

const LAMPORTS_PER_SOL: u64 = 1_000_000_000;

/// Anchor error 2002, `ConstraintSigner`: an account that must sign did not.
const PAYER_DID_NOT_SIGN: &str = "Custom(2002)";

#[test]
fn test_transfer_sol_with_cpi() {
    let program_id = transfer_sol::id();
    let mut svm = LiteSVM::new();
    let bytes = include_bytes!("../../../target/deploy/transfer_sol.so");
    svm.add_program(program_id, bytes).unwrap();
    let payer = create_wallet(&mut svm, 10 * LAMPORTS_PER_SOL).unwrap();

    let recipient = Keypair::new();

    let instruction = Instruction::new_with_bytes(
        program_id,
        &transfer_sol::instruction::TransferSolWithCpi {
            amount: LAMPORTS_PER_SOL,
        }
        .data(),
        transfer_sol::accounts::TransferSolWithCpiAccountConstraints {
            payer: payer.pubkey(),
            recipient: recipient.pubkey(),
            system_program: system_program::id(),
        }
        .to_account_metas(None),
    );

    send_transaction_from_instructions(
        &mut svm,
        vec![instruction],
        &[&payer],
        &payer.pubkey(),
        None,
    )
    .unwrap();

    let recipient_balance = svm.get_balance(&recipient.pubkey()).unwrap();
    assert_eq!(recipient_balance, LAMPORTS_PER_SOL);
}

#[test]
fn test_transfer_sol_with_program() {
    let program_id = transfer_sol::id();
    let mut svm = LiteSVM::new();
    let bytes = include_bytes!("../../../target/deploy/transfer_sol.so");
    svm.add_program(program_id, bytes).unwrap();
    let payer = create_wallet(&mut svm, 10 * LAMPORTS_PER_SOL).unwrap();

    // Create an account owned by our program with 1 SOL
    let payer_account = Keypair::new();
    let create_account_ix = anchor_lang::solana_program::system_instruction::create_account(
        &payer.pubkey(),
        &payer_account.pubkey(),
        LAMPORTS_PER_SOL,
        0,
        &program_id,
    );
    send_transaction_from_instructions(
        &mut svm,
        vec![create_account_ix],
        &[&payer, &payer_account],
        &payer.pubkey(),
        None,
    )
    .unwrap();

    // Now transfer SOL from the program-owned account to a recipient
    svm.expire_blockhash();
    let recipient = Keypair::new();

    let instruction = Instruction::new_with_bytes(
        program_id,
        &transfer_sol::instruction::TransferSolWithProgram {
            amount: LAMPORTS_PER_SOL,
        }
        .data(),
        transfer_sol::accounts::TransferSolWithProgramAccountConstraints {
            payer: payer_account.pubkey(),
            recipient: recipient.pubkey(),
        }
        .to_account_metas(None),
    );

    send_transaction_from_instructions(
        &mut svm,
        vec![instruction],
        &[&payer, &payer_account],
        &payer.pubkey(),
        None,
    )
    .unwrap();

    let recipient_balance = svm.get_balance(&recipient.pubkey()).unwrap();
    assert_eq!(recipient_balance, LAMPORTS_PER_SOL);
}

#[test]
fn test_transfer_sol_with_program_rejects_insufficient_funds() {
    let program_id = transfer_sol::id();
    let mut svm = LiteSVM::new();
    let bytes = include_bytes!("../../../target/deploy/transfer_sol.so");
    svm.add_program(program_id, bytes).unwrap();
    let payer = create_wallet(&mut svm, 10 * LAMPORTS_PER_SOL).unwrap();

    // Create an account owned by our program holding 1 SOL.
    let program_owned_account = Keypair::new();
    let create_account_ix = anchor_lang::solana_program::system_instruction::create_account(
        &payer.pubkey(),
        &program_owned_account.pubkey(),
        LAMPORTS_PER_SOL,
        0,
        &program_id,
    );
    send_transaction_from_instructions(
        &mut svm,
        vec![create_account_ix],
        &[&payer, &program_owned_account],
        &payer.pubkey(),
        None,
    )
    .unwrap();

    // Ask for more than the account holds: the checked subtraction must
    // reject the transfer instead of wrapping.
    svm.expire_blockhash();
    let recipient = Keypair::new();
    let instruction = Instruction::new_with_bytes(
        program_id,
        &transfer_sol::instruction::TransferSolWithProgram {
            amount: 2 * LAMPORTS_PER_SOL,
        }
        .data(),
        transfer_sol::accounts::TransferSolWithProgramAccountConstraints {
            payer: program_owned_account.pubkey(),
            recipient: recipient.pubkey(),
        }
        .to_account_metas(None),
    );

    let result = send_transaction_from_instructions(
        &mut svm,
        vec![instruction],
        &[&payer, &program_owned_account],
        &payer.pubkey(),
        None,
    );
    assert!(result.is_err(), "overdrawing the payer must fail");

    // Balances are untouched.
    assert_eq!(
        svm.get_balance(&program_owned_account.pubkey()).unwrap(),
        LAMPORTS_PER_SOL
    );
    assert_eq!(svm.get_balance(&recipient.pubkey()).unwrap_or(0), 0);
}

/// Alice holds 1 SOL in an account this program owns. Mallory asks the program
/// to move that SOL to her own wallet, and Alice's account does not sign. The
/// program can take lamports from any account it owns, so it must refuse
/// unless the account being debited signed.
#[test]
fn test_transfer_sol_with_program_requires_the_payer_to_sign() {
    let program_id = transfer_sol::id();
    let mut svm = LiteSVM::new();
    let bytes = include_bytes!("../../../target/deploy/transfer_sol.so");
    svm.add_program(program_id, bytes).unwrap();
    let alice = create_wallet(&mut svm, 10 * LAMPORTS_PER_SOL).unwrap();
    let mallory = create_wallet(&mut svm, 10 * LAMPORTS_PER_SOL).unwrap();

    let alice_program_account = Keypair::new();
    let create_account_instruction =
        anchor_lang::solana_program::system_instruction::create_account(
            &alice.pubkey(),
            &alice_program_account.pubkey(),
            LAMPORTS_PER_SOL,
            0,
            &program_id,
        );
    send_transaction_from_instructions(
        &mut svm,
        vec![create_account_instruction],
        &[&alice, &alice_program_account],
        &alice.pubkey(),
        None,
    )
    .unwrap();
    svm.expire_blockhash();

    let mut accounts = transfer_sol::accounts::TransferSolWithProgramAccountConstraints {
        payer: alice_program_account.pubkey(),
        recipient: mallory.pubkey(),
    }
    .to_account_metas(None);
    // Mallory cannot sign for Alice's account, so she marks it as not signing.
    accounts[0].is_signer = false;
    let instruction = Instruction::new_with_bytes(
        program_id,
        &transfer_sol::instruction::TransferSolWithProgram {
            amount: LAMPORTS_PER_SOL,
        }
        .data(),
        accounts,
    );
    let mallory_balance_before = svm.get_balance(&mallory.pubkey()).unwrap();

    let result = send_transaction_from_instructions(
        &mut svm,
        vec![instruction],
        &[&mallory],
        &mallory.pubkey(),
        None,
    );

    let error = format!("{:?}", result.expect_err("Alice's account did not sign"));
    assert!(
        error.contains(PAYER_DID_NOT_SIGN),
        "unexpected error: {error}"
    );
    assert_eq!(
        svm.get_balance(&alice_program_account.pubkey()).unwrap(),
        LAMPORTS_PER_SOL,
        "Mallory took SOL from Alice's account"
    );
    assert!(svm.get_balance(&mallory.pubkey()).unwrap() <= mallory_balance_before);
}
