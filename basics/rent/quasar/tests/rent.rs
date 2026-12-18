use quasar_lang::{Address, zeropod::ArrayString};
use quasar_rent::{AddressData, ID};
use quasar_test::Test;

const SYSTEM: Address = Address::new_from_array([0; 32]);

#[test]
fn create_system_account_sized_for_address_data() {
    let mut t = Test::new(ID, "quasar_rent");
    let payer = t.wallet(10_000_000_000);
    // The new account is a fresh keypair whose address the caller chooses.
    let new_account = t.set(Address::new_unique(), SYSTEM, 0, vec![]);

    let name = "Joe C";
    let address = "123 Main St";

    let outcome = t
        .run(quasar_rent::create_system_account::instruction(
            (payer, new_account, SYSTEM),
            AddressData {
                name: ArrayString::try_from(name).unwrap(),
                address: ArrayString::try_from(address).unwrap(),
            },
        ))
        .succeeds();

    // Verify the account was created with the expected data size:
    // borsh-style 4-byte length prefix + bytes for each String field.
    let expected_space = 4 + name.len() + 4 + address.len();
    assert_eq!(
        t.data(&new_account).len(),
        expected_space,
        "account data should be sized for the address data"
    );
    assert!(
        t.lamports(&new_account) > 0,
        "account should have rent-exempt lamports"
    );

    let logs = outcome.logs().join("\n");
    assert!(
        logs.contains("Creating a system account"),
        "should log creation"
    );
    assert!(
        logs.contains("Account created successfully"),
        "should log success"
    );
}
