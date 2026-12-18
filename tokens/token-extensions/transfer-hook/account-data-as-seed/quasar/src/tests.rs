use {
    crate::cpi::{InitializeExtraAccountMetaListInstruction, TransferHookInstruction},
    quasar_test::prelude::*,
    spl_discriminator::{ArrayDiscriminator, SplDiscriminate},
    spl_tlv_account_resolution::{
        account::ExtraAccountMeta, seeds::Seed, state::ExtraAccountMetaList,
    },
    spl_type_length_value::state::TlvStateBorrowed,
};

// Deterministic addresses keep tests independent of discovery order.
const PAYER: Pubkey = Pubkey::new_from_array([1; 32]);
const MINT: Pubkey = Pubkey::new_from_array([2; 32]);
const SOURCE_TOKEN: Pubkey = Pubkey::new_from_array([3; 32]);
const DESTINATION_TOKEN: Pubkey = Pubkey::new_from_array([4; 32]);

/// The Token Extensions program.
const TOKEN_EXTENSIONS_PROGRAM_ID: Pubkey =
    Pubkey::from_str_const("TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb");

/// Install `SOURCE_TOKEN` as a Token Extensions token account of `MINT` owned
/// by `owner`. `transferring` is the flag the Token Extensions program sets
/// on the account for the length of a transfer, and clears afterwards.
fn add_source_token(test: &mut Test, owner: Pubkey, transferring: bool) {
    // 165 base bytes: mint, owner, amount, delegate, state, and the rest.
    let mut data = vec![0u8; 165];
    data[..32].copy_from_slice(MINT.as_ref());
    data[32..64].copy_from_slice(owner.as_ref());
    data[108] = 1; // state: initialized
    data.push(2); // account type: token account
                  // TransferHookAccount extension: type 15, length 1, the flag.
    data.extend_from_slice(&[15, 0, 1, 0, transferring as u8]);
    test.set_account(Account::new(
        SOURCE_TOKEN,
        TOKEN_EXTENSIONS_PROGRAM_ID,
        1_000_000_000,
        data,
    ));
}

/// (extra_account_meta_list, counter) PDAs. The program derives these with
/// raw seed literals, so the test mirrors the derivation directly.
fn pdas() -> (Pubkey, Pubkey) {
    let program_id: Pubkey = crate::ID.into();
    let (meta_list, _) =
        Pubkey::find_program_address(&[b"extra-account-metas", MINT.as_ref()], &program_id);
    let (counter, _) = Pubkey::find_program_address(&[b"counter", PAYER.as_ref()], &program_id);
    (meta_list, counter)
}

/// The instruction the Token Extensions program sends a transfer hook. Its
/// discriminator is the type of the list's entry in the account.
struct Execute;

impl SplDiscriminate for Execute {
    const SPL_DISCRIMINATOR: ArrayDiscriminator =
        ArrayDiscriminator::new([105, 37, 101, 197, 75, 251, 102, 26]);
}

/// Read an ExtraAccountMetaList account with `spl-tlv-account-resolution`,
/// the crate the Token Extensions program reads it with during a transfer.
fn decode_extra_account_metas(data: &[u8]) -> Vec<ExtraAccountMeta> {
    assert_eq!(
        Execute::SPL_DISCRIMINATOR,
        ArrayDiscriminator::new_with_hash_input("spl-transfer-hook-interface:execute"),
    );
    let state = TlvStateBorrowed::unpack(data).expect("the account is not a list of entries");
    let metas = ExtraAccountMetaList::unpack_with_tlv_state::<Execute>(&state)
        .expect("the account holds no list for the transfer hook instruction")
        .to_vec();
    assert_eq!(
        data.len(),
        ExtraAccountMetaList::size_of(metas.len()).unwrap(),
        "the account is not the size of its list"
    );
    metas
}

/// During a transfer the Token Extensions program reads the mint's
/// ExtraAccountMetaList to work out which counter to pass the hook. The list
/// must decode to the seeds the Anchor version of this program stores:
/// "counter", then the 32 bytes at offset 32 of account 0, which is the
/// owner of the source token account.
#[quasar_test]
fn extra_account_meta_list_decodes_to_the_counter_seeds(test: &mut Test) {
    test.add(Wallet::new().at(PAYER));
    let (meta_list, counter) = pdas();
    test.send(InitializeExtraAccountMetaListInstruction {
        payer: PAYER,
        extra_account_meta_list: meta_list,
        mint: MINT,
        counter_account: counter,
    })
    .succeeds();

    let metas = decode_extra_account_metas(&test.account(meta_list).unwrap().data);
    assert_eq!(metas.len(), 1);
    // 1: an account of this program, found from seeds.
    assert_eq!(metas[0].discriminator, 1);
    assert_eq!(
        Seed::unpack_address_config(&metas[0].address_config).unwrap(),
        vec![
            Seed::Literal {
                bytes: b"counter".to_vec()
            },
            Seed::AccountData {
                account_index: 0,
                data_index: 32,
                length: 32
            },
        ]
    );
    assert!(!bool::from(metas[0].is_signer));
    assert!(bool::from(metas[0].is_writable));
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

    add_source_token(test, PAYER, true);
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

    add_source_token(test, PAYER, true);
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

/// No transfer is happening. Mallory sends the hook instruction herself,
/// naming a real token account. The hook must refuse: only the Token
/// Extensions program, in the middle of a transfer, may run it. Otherwise
/// anyone could add to the count without moving a token.
#[quasar_test]
fn hook_refuses_a_call_outside_a_transfer(test: &mut Test) {
    test.add(Wallet::new().at(PAYER));
    let (meta_list, counter) = pdas();
    test.send(InitializeExtraAccountMetaListInstruction {
        payer: PAYER,
        extra_account_meta_list: meta_list,
        mint: MINT,
        counter_account: counter,
    })
    .succeeds();

    // The token account exists but is not being transferred from.
    add_source_token(test, PAYER, false);
    test.send(TransferHookInstruction {
        source_token: SOURCE_TOKEN,
        mint: MINT,
        destination_token: DESTINATION_TOKEN,
        owner: PAYER,
        extra_account_meta_list: meta_list,
        counter_account: counter,
        _amount: 1,
    })
    .fails_with(crate::TransferError::IsNotCurrentlyTransferring);

    assert_eq!(
        u64::from_le_bytes(
            test.account(counter).unwrap().data[8..16]
                .try_into()
                .unwrap()
        ),
        0,
        "a direct call was counted as a transfer"
    );
}
