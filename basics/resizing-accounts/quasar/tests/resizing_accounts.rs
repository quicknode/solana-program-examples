use quasar_lang::{Address, error::Error, zeropod::ArrayString};
use quasar_realloc::{ID, MessageArgs};
use quasar_test::{Outcome, Test};

const SYSTEM: Address = Address::new_from_array([0; 32]);

/// A funded payer, and the message account's address: a random keypair (not
/// a PDA) - same as the Anchor version - so the caller passes it explicitly.
fn setup() -> (Test, Address, Address) {
    let mut t = Test::new(ID, "quasar_realloc");
    let payer = t.wallet(10_000_000_000);
    let message_account = t.set(Address::new_unique(), SYSTEM, 0, vec![]);
    (t, payer, message_account)
}

fn args(message: &str) -> MessageArgs {
    MessageArgs {
        message: ArrayString::try_from(message).unwrap(),
    }
}

fn initialize(t: &mut Test, payer: Address, message_account: Address, message: &str) {
    t.run(quasar_realloc::initialize::instruction(
        (payer, message_account, SYSTEM),
        args(message),
    ))
    .succeeds();
}

fn update(t: &mut Test, authority: Address, message_account: Address, message: &str) -> Outcome {
    t.run(quasar_realloc::update::instruction(
        (authority, message_account, SYSTEM),
        args(message),
    ))
}

/// Assert the account holds the expected message in Quasar 0.2's layout:
/// disc(1 byte = 1) + authority (32 bytes) + u32 LE length prefix + message
/// bytes, and nothing after them. Byte layout is part of what this example
/// demonstrates, so it is checked directly.
fn assert_message(t: &Test, message_account: &Address, authority: &Address, expected: &str) {
    let data = t.data(message_account);
    assert_eq!(data[0], 1, "discriminator");
    assert_eq!(&data[1..33], authority.as_ref(), "authority");
    let msg_len = u32::from_le_bytes(data[33..37].try_into().unwrap()) as usize;
    assert_eq!(msg_len, expected.len());
    assert_eq!(&data[37..37 + msg_len], expected.as_bytes());
    assert_eq!(data.len(), 37 + msg_len, "the account fits the message");
    assert_eq!(
        t.lamports(message_account),
        t.rent(data.len()),
        "the account holds exactly its rent-exempt balance"
    );
}

#[test]
fn initialize_stores_the_message() {
    let (mut t, payer, message_account) = setup();

    initialize(&mut t, payer, message_account, "Hello, World!");

    assert_message(&t, &message_account, &payer, "Hello, World!");
}

#[test]
fn update_with_a_longer_message_reallocs() {
    let (mut t, payer, message_account) = setup();

    // Initialize with a short message.
    initialize(&mut t, payer, message_account, "Hi");

    // Update with a longer message - `realloc` grows the account.
    let longer = "Hello, this is a much longer message!";
    update(&mut t, payer, message_account, longer).succeeds();

    assert_message(&t, &message_account, &payer, longer);
}

/// PAYER stores a message. Mallory then tries to replace it with an empty
/// string, which would also shrink the account and pay the freed rent to
/// Mallory. Only the wallet stored on the message account may update it.
#[test]
fn update_by_another_wallet_is_refused() {
    let (mut t, payer, message_account) = setup();
    let mallory = t.wallet(10_000_000_000);

    let message = "a long message that its author paid rent for";
    initialize(&mut t, payer, message_account, message);
    let lamports_before = t.lamports(&message_account);

    update(&mut t, mallory, message_account, "").fails(Error::HasOne);

    assert_message(&t, &message_account, &payer, message);
    assert_eq!(t.lamports(&message_account), lamports_before);
}
