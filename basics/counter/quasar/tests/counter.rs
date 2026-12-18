use quasar_counter::{Counter, ID};
use quasar_lang::Address;
use quasar_test::Test;

const SYSTEM: Address = Address::new_from_array([0; 32]);

fn counter_of(payer: &Address) -> Address {
    Address::find_program_address(&[b"counter", payer.as_ref()], &ID).0
}

/// A funded payer, and its counter PDA as an empty system account.
fn setup() -> (Test, Address, Address) {
    let mut t = Test::new(ID, "quasar_counter");
    let payer = t.wallet(10_000_000_000);
    let counter = t.set(counter_of(&payer), SYSTEM, 0, vec![]);
    (t, payer, counter)
}

#[test]
fn initialize_counter_creates_the_pda() {
    let (mut t, payer, counter) = setup();

    t.run(quasar_counter::initialize_counter::instruction(
        (payer, counter, SYSTEM),
        (),
    ))
    .succeeds();

    assert_eq!(t.read::<Counter>(&counter).count, 0);
}

#[test]
fn increment_advances_the_count() {
    let (mut t, payer, counter) = setup();
    t.run(quasar_counter::initialize_counter::instruction(
        (payer, counter, SYSTEM),
        (),
    ))
    .succeeds();

    t.run(quasar_counter::increment::instruction(counter, ()))
        .succeeds();

    assert_eq!(t.read::<Counter>(&counter).count, 1);
}
