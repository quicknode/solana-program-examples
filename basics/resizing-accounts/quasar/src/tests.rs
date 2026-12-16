use {
    crate::cpi::{InitializeInstruction, UpdateInstruction},
    quasar_test::prelude::*,
};

// Deterministic addresses keep tests independent of discovery order.
const PAYER: Pubkey = Pubkey::new_from_array([1; 32]);
// The message account is a random keypair (not a PDA) - same as the Anchor
// version - so the caller passes its address explicitly.
const MESSAGE_ACCOUNT: Pubkey = Pubkey::new_from_array([2; 32]);

/// Assert the account holds the expected message in Quasar's compact wire
/// layout: disc(1 byte = 1) + authority (32 bytes) + u16 LE length prefix +
/// message bytes.
/// `String<1024, 2>` uses a 2-byte length prefix: zeropod 0.3.3 rejects a
/// capacity that exceeds the prefix's range at compile time, so a 1024-byte
/// string can no longer use the default u8 prefix. Byte layout is part of
/// what this example demonstrates, so it is checked directly.
fn assert_message(test: &Test, expected: &str) {
    let account = test.account(MESSAGE_ACCOUNT).unwrap();
    assert_eq!(account.data[0], 1, "discriminator");
    assert_eq!(&account.data[1..33], PAYER.as_ref(), "authority");
    let msg_len = u16::from_le_bytes(account.data[33..35].try_into().unwrap()) as usize;
    assert_eq!(msg_len, expected.len());
    assert_eq!(&account.data[35..35 + msg_len], expected.as_bytes());
}

#[quasar_test]
fn initialize_stores_the_message(test: &mut Test) {
    test.add(Wallet::new().at(PAYER));

    test.send(InitializeInstruction {
        payer: PAYER,
        message_account: MESSAGE_ACCOUNT,
        message: "Hello, World!".to_string().into(),
    })
    .succeeds();

    assert_message(test, "Hello, World!");
}

#[quasar_test]
fn update_with_a_longer_message_reallocs(test: &mut Test) {
    test.add(Wallet::new().at(PAYER));

    // Initialize with a short message.
    test.send(InitializeInstruction {
        payer: PAYER,
        message_account: MESSAGE_ACCOUNT,
        message: "Hi".to_string().into(),
    })
    .succeeds();

    // Update with a longer message - set_inner grows the account (realloc).
    let longer = "Hello, this is a much longer message!";
    test.send(UpdateInstruction {
        authority: PAYER,
        message_account: MESSAGE_ACCOUNT,
        message: longer.to_string().into(),
    })
    .succeeds();

    assert_message(test, longer);
}

/// PAYER stores a message. Mallory then tries to replace it with an empty
/// string, which would also shrink the account and pay the freed rent to
/// Mallory. Only the wallet stored on the message account may update it.
#[quasar_test]
fn update_by_another_wallet_is_refused(test: &mut Test) {
    const MALLORY: Pubkey = Pubkey::new_from_array([3; 32]);
    test.add(Wallet::new().at(PAYER));
    test.add(Wallet::new().at(MALLORY));

    let message = "a long message that its author paid rent for";
    test.send(InitializeInstruction {
        payer: PAYER,
        message_account: MESSAGE_ACCOUNT,
        message: message.to_string().into(),
    })
    .succeeds();
    let lamports_before = test.account(MESSAGE_ACCOUNT).unwrap().lamports;

    test.send(UpdateInstruction {
        authority: MALLORY,
        message_account: MESSAGE_ACCOUNT,
        message: String::new().into(),
    })
    .fails_with(quasar_lang::error::QuasarError::HasOneMismatch);

    assert_message(test, message);
    assert_eq!(
        test.account(MESSAGE_ACCOUNT).unwrap().lamports,
        lamports_before
    );
}
