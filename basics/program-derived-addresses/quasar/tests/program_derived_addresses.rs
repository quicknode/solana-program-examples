use quasar_lang::Address;
use quasar_program_derived_addresses::{ID, PageVisits};
use quasar_test::Test;

const SYSTEM: Address = Address::new_from_array([0; 32]);

fn page_visits_of(payer: &Address) -> Address {
    Address::find_program_address(&[b"page_visits", payer.as_ref()], &ID).0
}

/// A funded payer, and its page-visits PDA as an empty system account.
fn setup() -> (Test, Address, Address) {
    let mut t = Test::new(ID, "quasar_program_derived_addresses");
    let payer = t.wallet(10_000_000_000);
    let page_visits = t.set(page_visits_of(&payer), SYSTEM, 0, vec![]);
    (t, payer, page_visits)
}

#[test]
fn create_page_visits_initializes_the_pda() {
    let (mut t, payer, page_visits) = setup();

    t.run(
        quasar_program_derived_addresses::create_page_visits::instruction(
            (payer, page_visits, SYSTEM),
            (),
        ),
    )
    .succeeds();

    // Byte layout is part of what this example demonstrates:
    // 1 byte discriminator (1) + 8 bytes u64 count (0).
    let data = t.data(&page_visits);
    assert_eq!(data.len(), 9);
    assert_eq!(data[0], 1); // discriminator
    assert_eq!(&data[1..], &[0u8; 8]); // page_visits = 0

    let state = t.read::<PageVisits>(&page_visits);
    assert_eq!(state.page_visits, 0);
}

#[test]
fn increment_page_visits_advances_the_count() {
    let (mut t, payer, page_visits) = setup();
    t.run(
        quasar_program_derived_addresses::create_page_visits::instruction(
            (payer, page_visits, SYSTEM),
            (),
        ),
    )
    .succeeds();

    // The user account is only used for PDA derivation, not as a signer.
    t.run(
        quasar_program_derived_addresses::increment_page_visits::instruction(
            (payer, page_visits),
            (),
        ),
    )
    .succeeds();

    let state = t.read::<PageVisits>(&page_visits);
    assert_eq!(
        state.page_visits, 1,
        "page_visits should be 1 after one increment"
    );
}
