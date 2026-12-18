use quasar_favorites::{Favorites, ID, SetFavoritesArgs};
use quasar_lang::{Address, zeropod::ArrayString};
use quasar_test::Test;

const SYSTEM: Address = Address::new_from_array([0; 32]);

fn favorites_of(user: &Address) -> Address {
    Address::find_program_address(&[b"favorites", user.as_ref()], &ID).0
}

#[test]
fn set_favorites_stores_number_and_color() {
    let mut t = Test::new(ID, "quasar_favorites");
    let user = t.wallet(10_000_000_000);
    let favorites = t.set(favorites_of(&user), SYSTEM, 0, vec![]);

    let args = SetFavoritesArgs {
        number: 42,
        color: ArrayString::try_from("blue").unwrap(),
    };
    t.run(quasar_favorites::set_favorites::instruction(
        (user, favorites, SYSTEM),
        args,
    ))
    .succeeds();

    // The byte layout is part of what this example demonstrates: a fixed
    // field (number) followed by a dynamic field (color).
    //   [disc(1)] [number(8 bytes)] [color: u32 prefix + bytes]
    let data = t.data(&favorites);
    assert_eq!(data[0], 1, "discriminator");
    let number = u64::from_le_bytes(data[1..9].try_into().unwrap());
    assert_eq!(number, 42, "favourite number");
    assert_eq!(
        u32::from_le_bytes(data[9..13].try_into().unwrap()),
        4,
        "color length"
    );
    assert_eq!(&data[13..17], b"blue", "color data");
    assert_eq!(data.len(), 17, "the account holds exactly its content");

    let state = t.read::<Favorites>(&favorites);
    assert_eq!(state.number, 42);
    assert_eq!(state.color, "blue");
}
