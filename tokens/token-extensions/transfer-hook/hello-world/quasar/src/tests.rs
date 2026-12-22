use {
    crate::cpi::{
        InitializeExtraAccountMetaListInstruction, InitializeInstruction, TransferHookInstruction,
    },
    quasar_test::prelude::*,
    spl_discriminator::{ArrayDiscriminator, SplDiscriminate},
    spl_tlv_account_resolution::{account::ExtraAccountMeta, state::ExtraAccountMetaList},
    spl_type_length_value::state::TlvStateBorrowed,
};

// Deterministic addresses keep tests independent of discovery order.
const PAYER: Pubkey = Pubkey::new_from_array([1; 32]);
const MINT: Pubkey = Pubkey::new_from_array([2; 32]);
const SOURCE_TOKEN: Pubkey = Pubkey::new_from_array([3; 32]);
const DESTINATION_TOKEN: Pubkey = Pubkey::new_from_array([4; 32]);
const OWNER: Pubkey = Pubkey::new_from_array([5; 32]);

/// ExtraAccountMetaList PDA. The program derives it with raw seed literals,
/// so the test mirrors the derivation directly.
fn meta_list_pda() -> Pubkey {
    let program_id: Pubkey = crate::ID.into();
    Pubkey::find_program_address(&[b"extra-account-metas", MINT.as_ref()], &program_id).0
}

#[quasar_test]
fn initialize_creates_a_mint_with_the_transfer_hook_extension(test: &mut Test) {
    test.add(Wallet::new().at(PAYER));

    test.send(InitializeInstruction {
        payer: PAYER,
        mint_account: MINT,
        decimals: 2,
    })
    .succeeds();

    // The mint is now owned by Token-2022 and sized for the extension TLV.
    let mint = test.account(MINT).expect("mint missing");
    assert_eq!(mint.owner, SPL_TOKEN_2022_PROGRAM_ID);
    assert_eq!(mint.data.len(), 234);
}

#[quasar_test]
fn initialize_extra_account_meta_list_creates_the_pda(test: &mut Test) {
    test.add(Wallet::new().at(PAYER));

    // The mint does not need to exist for PDA derivation, just an address.
    test.send(InitializeExtraAccountMetaListInstruction {
        payer: PAYER,
        extra_account_meta_list: meta_list_pda(),
        mint: MINT,
    })
    .succeeds();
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

/// The hook needs no extra accounts, so the list the Token Extensions
/// program reads during a transfer must decode as empty, as the Anchor
/// version's does.
#[quasar_test]
fn extra_account_meta_list_decodes_to_an_empty_list(test: &mut Test) {
    test.add(Wallet::new().at(PAYER));
    test.send(InitializeExtraAccountMetaListInstruction {
        payer: PAYER,
        extra_account_meta_list: meta_list_pda(),
        mint: MINT,
    })
    .succeeds();

    let metas = decode_extra_account_metas(&test.account(meta_list_pda()).unwrap().data);
    assert!(metas.is_empty());
}

#[quasar_test]
fn transfer_hook_logs_and_succeeds(test: &mut Test) {
    test.add(Wallet::new().at(OWNER));

    test.send(TransferHookInstruction {
        source_token: SOURCE_TOKEN,
        mint: MINT,
        destination_token: DESTINATION_TOKEN,
        owner: OWNER,
        extra_account_meta_list: meta_list_pda(),
        _amount: 1,
    })
    .succeeds();
}
