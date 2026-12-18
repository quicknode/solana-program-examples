use quasar_close_account::{CreateUserArgs, ID, User};
use quasar_lang::{Address, ProgramError, zeropod::ArrayString};
use quasar_test::Test;

const SYSTEM: Address = Address::new_from_array([0; 32]);

fn user_account_of(user: &Address) -> Address {
    Address::find_program_address(&[b"USER", user.as_ref()], &ID).0
}

/// A funded wallet, and its user PDA as an empty system account.
fn wallet_with_pda(t: &mut Test) -> (Address, Address) {
    let user = t.wallet(10_000_000_000);
    let user_account = t.set(user_account_of(&user), SYSTEM, 0, vec![]);
    (user, user_account)
}

fn create_user(t: &mut Test, user: Address, user_account: Address) {
    let args = CreateUserArgs {
        name: ArrayString::try_from("Alice").unwrap(),
    };
    t.run(quasar_close_account::create_user::instruction(
        (user, user_account, SYSTEM),
        args,
    ))
    .succeeds();
}

#[test]
fn create_user_stores_bump_owner_and_name() {
    let mut t = Test::new(ID, "quasar_close_account");
    let (user, user_account) = wallet_with_pda(&mut t);

    create_user(&mut t, user, user_account);

    // The byte layout is part of what this example demonstrates:
    //   [disc(1)] [bump(1) + user(32)] [name: u32 prefix + bytes]
    let data = t.data(&user_account);
    assert_eq!(data[0], 1, "discriminator should be 1");
    let bump = data[1];
    assert_ne!(bump, 0, "bump should be nonzero");
    assert_eq!(
        bump,
        Address::find_program_address(&[b"USER", user.as_ref()], &ID).1,
        "the stored bump should be the canonical one"
    );
    assert_eq!(
        &data[2..34],
        user.as_ref(),
        "stored user should match signer"
    );
    assert_eq!(
        u32::from_le_bytes(data[34..38].try_into().unwrap()),
        5,
        "name length"
    );
    assert_eq!(&data[38..43], b"Alice", "name data");

    let state = t.read::<User>(&user_account);
    assert_eq!(state.name, "Alice");
}

#[test]
fn close_user_drains_the_account_back_to_the_user() {
    let mut t = Test::new(ID, "quasar_close_account");
    let (user, user_account) = wallet_with_pda(&mut t);
    create_user(&mut t, user, user_account);
    let rent = t.lamports(&user_account);
    assert_ne!(rent, 0, "creation should have funded the PDA");
    let user_lamports = t.lamports(&user);

    t.run(quasar_close_account::close_user::instruction(
        (user, user_account),
        (),
    ))
    .succeeds();

    // Closed: no lamports, no data, and owned by the system program again.
    assert_eq!(t.lamports(&user_account), 0);
    assert!(t.data(&user_account).is_empty());
    assert_eq!(t.owner(&user_account), SYSTEM);
    assert_eq!(t.lamports(&user), user_lamports + rent);
}

#[test]
fn close_user_rejects_a_non_owner() {
    let mut t = Test::new(ID, "quasar_close_account");
    let (victim, victim_account) = wallet_with_pda(&mut t);
    let attacker = t.wallet(10_000_000_000);
    create_user(&mut t, victim, victim_account);

    // The attacker signs as `user` but passes the victim's account: the PDA
    // derivation check must reject it before any lamports move. Account
    // order matches CloseUserAccountConstraints: [user, user_account].
    t.run(quasar_close_account::close_user::instruction(
        (attacker, victim_account),
        (),
    ))
    .fails(ProgramError::InvalidSeeds);
    assert!(
        !t.data(&victim_account).is_empty(),
        "the victim's account must survive the failed close"
    );
}
