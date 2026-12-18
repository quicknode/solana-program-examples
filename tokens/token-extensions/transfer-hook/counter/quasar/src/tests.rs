use {
    crate::cpi::{InitializeExtraAccountMetaListInstruction, TransferHookInstruction},
    quasar_test::prelude::*,
};

// Deterministic addresses keep tests independent of discovery order.
const PAYER: Pubkey = Pubkey::new_from_array([1; 32]);
const MINT: Pubkey = Pubkey::new_from_array([2; 32]);
const SOURCE_TOKEN: Pubkey = Pubkey::new_from_array([3; 32]);
const DESTINATION_TOKEN: Pubkey = Pubkey::new_from_array([4; 32]);
const OWNER: Pubkey = Pubkey::new_from_array([5; 32]);

/// (extra_account_meta_list, counter) PDAs for `mint`. Each token has its own
/// counter. The program derives these with
/// raw seed literals, so the test mirrors the derivation directly.
fn pdas_for(mint: Pubkey) -> (Pubkey, Pubkey) {
    let program_id: Pubkey = crate::ID.into();
    let (meta_list, _) =
        Pubkey::find_program_address(&[b"extra-account-metas", mint.as_ref()], &program_id);
    let (counter, _) = Pubkey::find_program_address(&[b"counter", mint.as_ref()], &program_id);
    (meta_list, counter)
}

fn pdas() -> (Pubkey, Pubkey) {
    pdas_for(MINT)
}

fn initialize(test: &mut Test) -> (Pubkey, Pubkey) {
    test.add(Wallet::new().at(PAYER));
    let (meta_list, counter) = pdas();

    test.send(InitializeExtraAccountMetaListInstruction {
        payer: PAYER,
        extra_account_meta_list: meta_list,
        mint: MINT,
        counter_account: counter,
    })
    .succeeds();

    (meta_list, counter)
}

#[quasar_test]
fn initialize_creates_meta_list_and_counter(test: &mut Test) {
    initialize(test);
}

#[quasar_test]
fn transfer_hook_increments_counter(test: &mut Test) {
    let (meta_list, counter) = initialize(test);

    test.send(TransferHookInstruction {
        source_token: SOURCE_TOKEN,
        mint: MINT,
        destination_token: DESTINATION_TOKEN,
        owner: OWNER,
        extra_account_meta_list: meta_list,
        counter_account: counter,
        _amount: 1,
    })
    .succeeds();

    // Layout is [8-byte header][u64 counter]; the byte offset is the point of
    // this program, so check the bytes directly.
    let account = test.account(counter).expect("counter account missing");
    let count = u64::from_le_bytes(account.data[8..16].try_into().unwrap());
    assert_eq!(count, 1, "counter should be 1 after one transfer");
}

/// Mallory calls the hook directly and passes the mint's ExtraAccountMetaList
/// where the counter belongs. The hook adds one to the bytes it treats as the
/// count, which in that account is the length of the list, and the Token
/// Extensions program can then no longer read the list: every transfer of the
/// mint fails from then on. The hook must refuse any account but the counter.
#[quasar_test]
fn hook_refuses_a_counter_account_that_is_not_the_counter(test: &mut Test) {
    test.add(Wallet::new().at(PAYER));
    let (meta_list, counter) = pdas();

    test.send(InitializeExtraAccountMetaListInstruction {
        payer: PAYER,
        extra_account_meta_list: meta_list,
        mint: MINT,
        counter_account: counter,
    })
    .succeeds();
    let meta_list_before = test.account(meta_list).unwrap().data.clone();

    test.send(TransferHookInstruction {
        source_token: SOURCE_TOKEN,
        mint: MINT,
        destination_token: DESTINATION_TOKEN,
        owner: OWNER,
        // The hook does not read this account, so any address will do.
        extra_account_meta_list: Pubkey::new_from_array([9; 32]),
        counter_account: meta_list,
        _amount: 1,
    })
    .fails(ProgramError::InvalidSeeds);

    assert_eq!(
        test.account(meta_list).unwrap().data,
        meta_list_before,
        "the mint's ExtraAccountMetaList was overwritten"
    );
}

/// Two tokens use this hook program. With one counter shared by the whole
/// program, whoever set up their token first owned the only counter: setting
/// up a second token failed because the counter already existed, so no other
/// token could ever use the program. Each token now has its own counter.
#[quasar_test]
fn a_second_token_sets_up_its_own_counter(test: &mut Test) {
    const SECOND_MINT: Pubkey = Pubkey::new_from_array([6; 32]);
    test.add(Wallet::new().at(PAYER));

    let (first_meta_list, first_counter) = pdas_for(MINT);
    let (second_meta_list, second_counter) = pdas_for(SECOND_MINT);
    assert_ne!(first_counter, second_counter);

    test.send(InitializeExtraAccountMetaListInstruction {
        payer: PAYER,
        extra_account_meta_list: first_meta_list,
        mint: MINT,
        counter_account: first_counter,
    })
    .succeeds();
    test.send(InitializeExtraAccountMetaListInstruction {
        payer: PAYER,
        extra_account_meta_list: second_meta_list,
        mint: SECOND_MINT,
        counter_account: second_counter,
    })
    .succeeds();
    assert!(test.account(second_counter).is_some());

    // The list tells the Token Extensions program how to find the counter:
    // a PDA of this program (1) from the literal "counter" (type 1, length
    // 7) and the address of account 1, the mint (type 3, index 1).
    let meta_list = test.account(first_meta_list).unwrap();
    assert_eq!(meta_list.data[16], 1);
    assert_eq!(&meta_list.data[17..19], &[1, 7]);
    assert_eq!(&meta_list.data[19..26], b"counter");
    assert_eq!(&meta_list.data[26..28], &[3, 1]);
}
