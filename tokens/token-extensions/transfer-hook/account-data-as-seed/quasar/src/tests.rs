use {
    crate::cpi::{InitializeExtraAccountMetaListInstruction, TransferHookInstruction},
    quasar_test::prelude::*,
};

// Deterministic addresses keep tests independent of discovery order.
const PAYER: Pubkey = Pubkey::new_from_array([1; 32]);
const MINT: Pubkey = Pubkey::new_from_array([2; 32]);
const SOURCE_TOKEN: Pubkey = Pubkey::new_from_array([3; 32]);
const DESTINATION_TOKEN: Pubkey = Pubkey::new_from_array([4; 32]);

/// (extra_account_meta_list, counter) PDAs. The program derives these with
/// raw seed literals, so the test mirrors the derivation directly.
fn pdas() -> (Pubkey, Pubkey) {
    let program_id: Pubkey = crate::ID.into();
    let (meta_list, _) =
        Pubkey::find_program_address(&[b"extra-account-metas", MINT.as_ref()], &program_id);
    let (counter, _) = Pubkey::find_program_address(&[b"counter", PAYER.as_ref()], &program_id);
    (meta_list, counter)
}

#[quasar_test]
fn initialize_then_transfer_hook_increments_the_counter(test: &mut Test) {
    test.add(Wallet::new().at(PAYER));
    let (meta_list, counter) = pdas();

    test.send(InitializeExtraAccountMetaListInstruction {
        payer: PAYER,
        extra_account_meta_list: meta_list,
        mint: MINT,
        counter_account: counter,
    })
    .succeeds();

    test.send(TransferHookInstruction {
        source_token: SOURCE_TOKEN,
        mint: MINT,
        destination_token: DESTINATION_TOKEN,
        // The counter belongs to the wallet sending the tokens, here PAYER.
        owner: PAYER,
        extra_account_meta_list: meta_list,
        counter_account: counter,
        _amount: 1,
    })
    .succeeds();

    // Layout is [8-byte header][u64 counter]; the byte offset is the point of
    // this program, so check the bytes directly.
    let account = test.account(counter).expect("counter missing");
    let count = u64::from_le_bytes(account.data[8..16].try_into().unwrap());
    assert_eq!(count, 1, "counter should be 1");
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
        owner: PAYER,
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
