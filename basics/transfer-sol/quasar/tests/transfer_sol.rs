use quasar_lang::{Address, ProgramError, client::Instruction};
use quasar_test::Test;
use quasar_transfer_sol::{ID, TransferArgs, TransferSolError};

const SYSTEM: Address = Address::new_from_array([0; 32]);
const WALLET_LAMPORTS: u64 = 10_000_000_000;

fn new_test() -> Test {
    Test::new(ID, "quasar_transfer_sol")
}

/// Install a zero-data account owned by this program: direct lamport
/// manipulation is only allowed on program-owned accounts.
fn add_program_owned_account(t: &mut Test, lamports: u64) -> Address {
    t.set(Address::new_unique(), ID, lamports, vec![])
}

/// `transfer_sol_with_program`, with the payer signing. The payer is an
/// `UncheckedAccount` in the program (see its accounts struct), so the
/// generated instruction does not mark it as a signer.
fn transfer_with_program(payer: Address, recipient: Address, amount: u64) -> Instruction {
    let mut instruction = quasar_transfer_sol::transfer_sol_with_program::instruction(
        (payer, recipient),
        TransferArgs { amount },
    );
    instruction.accounts[0].is_signer = true;
    instruction
}

#[test]
fn transfer_with_cpi_moves_lamports() {
    let mut t = new_test();
    let payer = t.wallet(WALLET_LAMPORTS);
    // The recipient starts as an empty system account.
    let recipient = t.set(Address::new_unique(), SYSTEM, 0, vec![]);
    let amount = 1_000_000_000; // 1 SOL

    t.run(quasar_transfer_sol::transfer_sol_with_cpi::instruction(
        (payer, recipient, SYSTEM),
        TransferArgs { amount },
    ))
    .succeeds();

    assert_eq!(t.lamports(&payer), WALLET_LAMPORTS - amount);
    assert_eq!(t.lamports(&recipient), amount);
}

#[test]
fn transfer_with_program_moves_lamports_directly() {
    let mut t = new_test();
    let amount = 500_000_000; // 0.5 SOL

    // The payer must be owned by our program for direct lamport manipulation.
    let payer = add_program_owned_account(&mut t, 2_000_000_000);
    let recipient = add_program_owned_account(&mut t, 1_000_000_000);

    t.run(transfer_with_program(payer, recipient, amount))
        .succeeds();

    assert_eq!(t.lamports(&payer), 2_000_000_000 - amount);
    assert_eq!(t.lamports(&recipient), 1_000_000_000 + amount);
}

#[test]
fn transfer_with_program_rejects_a_foreign_owned_payer() {
    let mut t = new_test();
    let amount = 500_000_000; // 0.5 SOL

    // The payer is owned by the system program, not this program, so the
    // owner constraint must reject the transfer before any lamports move.
    let payer = t.wallet(2_000_000_000);
    let recipient = add_program_owned_account(&mut t, 1_000_000_000);

    t.run(transfer_with_program(payer, recipient, amount))
        .fails(TransferSolError::PayerNotOwnedByProgram);
}

#[test]
fn transfer_with_program_rejects_insufficient_funds() {
    let mut t = new_test();
    let payer_lamports = 100_000_000; // 0.1 SOL
    let amount = 500_000_000; // 0.5 SOL, more than the payer holds

    let payer = add_program_owned_account(&mut t, payer_lamports);
    let recipient = add_program_owned_account(&mut t, 1_000_000_000);

    t.run(transfer_with_program(payer, recipient, amount))
        .fails(TransferSolError::InsufficientFunds);

    // No lamports moved.
    assert_eq!(t.lamports(&payer), payer_lamports);
}

/// Alice holds 2 SOL in an account this program owns. Mallory asks the program
/// to move some of it to her own account, and Alice's account does not sign.
/// The program can take lamports from any account it owns, so it must refuse
/// unless the account being debited signed.
#[test]
fn transfer_with_program_requires_the_payer_to_sign() {
    let mut t = new_test();
    let amount = 500_000_000; // 0.5 SOL

    let alice = add_program_owned_account(&mut t, 2_000_000_000);
    let mallory = t.wallet(WALLET_LAMPORTS);

    let mut instruction = transfer_with_program(alice, mallory, amount);
    // Mallory cannot sign for Alice's account, so she marks it as not signing.
    instruction.accounts[0].is_signer = false;

    t.run(instruction)
        .fails(ProgramError::MissingRequiredSignature);
    assert_eq!(t.lamports(&alice), 2_000_000_000);
}
