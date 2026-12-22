use quasar_checking_accounts::ID;
use quasar_lang::Address;
use quasar_test::Test;

const SYSTEM: Address = Address::new_from_array([0; 32]);

#[test]
fn check_accounts_accepts_a_valid_account_set() {
    let mut t = Test::new(ID, "quasar_checking_accounts");
    let payer = t.wallet(10_000_000_000);
    // The account to create is an empty system account, the "not yet
    // created" shape this instruction expects.
    let account_to_create = t.set(Address::new_unique(), SYSTEM, 0, vec![]);
    // The account to change already exists and is owned by this program.
    let account_to_change = t.set(Address::new_unique(), ID, 1_000_000, vec![0u8; 32]);

    t.run(quasar_checking_accounts::check_accounts::instruction(
        (payer, account_to_create, account_to_change, SYSTEM),
        (),
    ))
    .succeeds();
}
