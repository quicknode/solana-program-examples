use quasar_account_data::{AddressInfo, CreateAddressInfoArgs, ID};
use quasar_lang::{Address, zeropod::ArrayString};
use quasar_test::Test;

const SYSTEM: Address = Address::new_from_array([0; 32]);

fn address_info_of(payer: &Address) -> Address {
    Address::find_program_address(&[b"address_info", payer.as_ref()], &ID).0
}

/// Reads a `u32` length prefix at `at`.
fn length_at(data: &[u8], at: usize) -> usize {
    u32::from_le_bytes(data[at..at + 4].try_into().unwrap()) as usize
}

#[test]
fn create_address_info_stores_the_dynamic_layout() {
    let mut t = Test::new(ID, "quasar_account_data");
    let payer = t.wallet(10_000_000_000);
    let address_info = t.set(address_info_of(&payer), SYSTEM, 0, vec![]);

    let args = CreateAddressInfoArgs {
        house_number: 42,
        name: ArrayString::try_from("Alice").unwrap(),
        street: ArrayString::try_from("Main Street").unwrap(),
        city: ArrayString::try_from("New York").unwrap(),
    };
    t.run(quasar_account_data::create_address_info::instruction(
        (payer, address_info, SYSTEM),
        args,
    ))
    .succeeds();

    // The byte layout is the point of this example: a Quasar 0.2
    // `#[account]` stores its fields in order, in Borsh's encoding, so each
    // string is a u32 length followed by its bytes.
    //   [disc: 1][house_number: u8]
    //   [name_len: u32][name bytes][street_len: u32][street bytes][city_len: u32][city bytes]
    let data = t.data(&address_info);
    assert_eq!(data[0], 1, "discriminator");
    assert_eq!(data[1], 42, "house_number");

    let name_len = length_at(data, 2);
    assert_eq!(name_len, 5);
    let name_start = 2 + 4;
    assert_eq!(&data[name_start..name_start + name_len], b"Alice");

    let street_at = name_start + name_len;
    let street_len = length_at(data, street_at);
    assert_eq!(street_len, 11);
    let street_start = street_at + 4;
    assert_eq!(
        &data[street_start..street_start + street_len],
        b"Main Street"
    );

    let city_at = street_start + street_len;
    let city_len = length_at(data, city_at);
    assert_eq!(city_len, 8);
    let city_start = city_at + 4;
    assert_eq!(&data[city_start..city_start + city_len], b"New York");
    assert_eq!(data.len(), city_start + city_len, "no unused room is left");

    let state = t.read::<AddressInfo>(&address_info);
    assert_eq!(state.house_number, 42);
    assert_eq!(state.name, "Alice");
    assert_eq!(state.street, "Main Street");
    assert_eq!(state.city, "New York");
}
