use quasar_create_account::ID;
use quasar_lang::Address;
use quasar_test::Test;

const SYSTEM: Address = Address::new_from_array([0; 32]);

#[test]
fn create_system_account_funds_a_rent_exempt_account() {
    let mut t = Test::new(ID, "quasar_create_account");
    let payer = t.wallet(10_000_000_000);
    // The new account starts as an empty system account, the exact shape the
    // system program's create_account CPI expects.
    let new_account = t.set(Address::new_unique(), SYSTEM, 0, vec![]);

    t.run(quasar_create_account::create_system_account::instruction(
        (payer, new_account, SYSTEM),
        (),
    ))
    .succeeds();

    // Verify the new account exists and is owned by the system program.
    assert_eq!(
        t.owner(&new_account),
        SYSTEM,
        "account should be system-owned"
    );
    assert!(
        t.lamports(&new_account) > 0,
        "account should have rent-exempt lamports"
    );
    assert_eq!(
        t.data(&new_account).len(),
        0,
        "account should have zero data"
    );
}
