use {
    quasar_lang::{Address, ProgramError, client::Instruction, wrapper::ProgramId},
    quasar_spl::prelude::Token2022,
    quasar_test::Test,
    quasar_transfer_hook_cost::{ExecuteArgs, ID, TransferError},
};

// Deterministic addresses keep tests independent of discovery order.
const SYSTEM: Address = Address::new_from_array([0; 32]);
const PAYER: Address = Address::new_from_array([1; 32]);
const MINT: Address = Address::new_from_array([2; 32]);
const SOURCE_TOKEN: Address = Address::new_from_array([3; 32]);
const DESTINATION_TOKEN: Address = Address::new_from_array([4; 32]);
const OWNER: Address = Address::new_from_array([5; 32]);

/// The program, with `PAYER` funded and the other wallets present.
fn setup() -> Test {
    let mut t = Test::new(ID, "quasar_transfer_hook_cost");
    t.set(PAYER, SYSTEM, 10_000_000_000, vec![]);
    for key in [MINT, DESTINATION_TOKEN, OWNER] {
        t.set(key, SYSTEM, 0, vec![]);
    }
    t
}

/// Install `SOURCE_TOKEN` as a Token Extensions token account of `MINT` owned
/// by `owner`. `transferring` is the flag the Token Extensions program sets
/// on the account for the length of a transfer, and clears afterwards.
fn add_source_token(t: &mut Test, owner: Address, transferring: bool) {
    // 165 base bytes: mint, owner, amount, delegate, state, and the rest.
    let mut data = vec![0u8; 165];
    data[..32].copy_from_slice(MINT.as_ref());
    data[32..64].copy_from_slice(owner.as_ref());
    data[108] = 1; // state: initialized
    data.push(2); // account type: token account
    // TransferHookAccount extension: type 15, length 1, the flag.
    data.extend_from_slice(&[15, 0, 1, 0, transferring as u8]);
    t.set(SOURCE_TOKEN, Token2022::ID, 1_000_000_000, data);
}

/// (extra_account_meta_list, counter) PDAs for `mint`. Each token has its own
/// counter. The program derives these with
/// raw seed literals, so the test mirrors the derivation directly.
fn pdas_for(mint: Address) -> (Address, Address) {
    let (meta_list, _) =
        Address::find_program_address(&[b"extra-account-metas", mint.as_ref()], &ID);
    let (counter, _) = Address::find_program_address(&[b"counter", mint.as_ref()], &ID);
    (meta_list, counter)
}

fn pdas() -> (Address, Address) {
    pdas_for(MINT)
}

/// The `initialize_extra_account_meta_list` instruction for `mint`, with the
/// PDAs it creates added to the test as empty accounts.
fn initialize_instruction(t: &mut Test, mint: Address) -> Instruction {
    let (meta_list, counter) = pdas_for(mint);
    t.set(meta_list, SYSTEM, 0, vec![]);
    t.set(counter, SYSTEM, 0, vec![]);
    let accounts = (PAYER, meta_list, mint, counter, SYSTEM);
    quasar_transfer_hook_cost::initialize_extra_account_meta_list::instruction(accounts, ())
}

fn initialize(t: &mut Test) -> (Address, Address) {
    let instruction = initialize_instruction(t, MINT);
    t.run(instruction).succeeds();
    pdas()
}

fn transfer_hook(meta_list: Address, counter: Address) -> Instruction {
    let accounts = (
        SOURCE_TOKEN,
        MINT,
        DESTINATION_TOKEN,
        OWNER,
        meta_list,
        counter,
    );
    quasar_transfer_hook_cost::transfer_hook::instruction(accounts, ExecuteArgs { amount: 25 })
}

fn count(t: &Test, counter: &Address) -> u64 {
    u64::from_le_bytes(t.data(counter)[8..16].try_into().unwrap())
}

#[test]
fn initialize_then_hook_increments_the_transfer_counter() {
    let mut t = setup();
    let (meta_list, counter) = initialize(&mut t);

    // Transfer hook with amount = 25 (below the large-transfer threshold).
    add_source_token(&mut t, OWNER, true);
    t.run(transfer_hook(meta_list, counter)).succeeds();

    // Layout is [8-byte header][u64 counter]; the byte offset is the point of
    // this program, so check the byte directly.
    assert_eq!(count(&t, &counter), 1, "counter should be 1");
}

/// Mallory calls the hook directly and passes the mint's ExtraAccountMetaList
/// where the counter belongs. The hook adds one to the bytes it treats as the
/// count, which in that account is the length of the list, and the Token
/// Extensions program can then no longer read the list: every transfer of the
/// mint fails from then on. The hook must refuse any account but the counter.
#[test]
fn hook_refuses_a_counter_account_that_is_not_the_counter() {
    let mut t = setup();
    let (meta_list, _) = initialize(&mut t);
    let meta_list_before = t.data(&meta_list).to_vec();

    add_source_token(&mut t, OWNER, true);
    // The hook does not read this account, so any address will do.
    let unread = t.set(Address::new_from_array([9; 32]), SYSTEM, 0, vec![]);
    t.run(transfer_hook(unread, meta_list))
        .fails(ProgramError::InvalidSeeds);

    assert_eq!(
        t.data(&meta_list),
        meta_list_before,
        "the mint's ExtraAccountMetaList was overwritten"
    );
}

/// Two tokens use this hook program. With one counter shared by the whole
/// program, whoever set up their token first owned the only counter: setting
/// up a second token failed because the counter already existed, so no other
/// token could ever use the program. Each token now has its own counter.
#[test]
fn a_second_token_sets_up_its_own_counter() {
    const SECOND_MINT: Address = Address::new_from_array([6; 32]);
    let mut t = setup();
    t.set(SECOND_MINT, SYSTEM, 0, vec![]);

    let (first_meta_list, first_counter) = pdas_for(MINT);
    let (_, second_counter) = pdas_for(SECOND_MINT);
    assert_ne!(first_counter, second_counter);

    let first = initialize_instruction(&mut t, MINT);
    t.run(first).succeeds();
    let second = initialize_instruction(&mut t, SECOND_MINT);
    t.run(second).succeeds();
    assert_eq!(t.owner(&second_counter), ID);

    // The list tells the Token Extensions program how to find the counter:
    // a PDA of this program (1) from the literal "counter" (type 1, length
    // 7) and the address of account 1, the mint (type 3, index 1).
    let meta_list = t.data(&first_meta_list);
    assert_eq!(meta_list[16], 1);
    assert_eq!(&meta_list[17..19], &[1, 7]);
    assert_eq!(&meta_list[19..26], b"counter");
    assert_eq!(&meta_list[26..28], &[3, 1]);
}

/// No transfer is happening. Mallory sends the hook instruction herself,
/// naming a real token account. The hook must refuse: only the Token
/// Extensions program, in the middle of a transfer, may run it. Otherwise
/// anyone could add to the count without moving a token.
#[test]
fn hook_refuses_a_call_outside_a_transfer() {
    let mut t = setup();
    let (meta_list, counter) = initialize(&mut t);

    // The token account exists but is not being transferred from.
    add_source_token(&mut t, OWNER, false);
    t.run(transfer_hook(meta_list, counter))
        .fails(TransferError::IsNotCurrentlyTransferring);

    assert_eq!(
        count(&t, &counter),
        0,
        "a direct call was counted as a transfer"
    );
}

/// The counter used to be one byte. After 255 transfers of a token the next
/// transfer made the count overflow, the hook failed, and the token could not
/// be transferred again by anyone. Here the count already stands at 255 and
/// the hook runs for one more transfer.
#[test]
fn hook_still_runs_after_255_transfers() {
    let mut t = setup();
    let (meta_list, counter) = initialize(&mut t);

    // The count follows the 8-byte header, lowest byte first.
    let mut data = t.data(&counter).to_vec();
    data[8] = 255;
    let lamports = t.lamports(&counter);
    t.set(counter, ID, lamports, data);

    add_source_token(&mut t, OWNER, true);
    t.run(transfer_hook(meta_list, counter)).succeeds();

    assert_eq!(count(&t, &counter), 256);
}
