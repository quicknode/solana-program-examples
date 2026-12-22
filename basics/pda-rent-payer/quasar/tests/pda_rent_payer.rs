use quasar_lang::{Address, ProgramError, error::Error};
use quasar_pda_rent_payer::{ID, InitRentVaultArgs, RentVaultConfig, error::RentVaultError};
use quasar_test::{Outcome, Test};

const SYSTEM: Address = Address::new_from_array([0; 32]);
const FUND_AMOUNT: u64 = 5_000_000_000; // 5 SOL

/// The loader that owns every upgradeable program and its `ProgramData`
/// account.
const UPGRADEABLE_LOADER_ID: Address =
    Address::from_str_const("BPFLoaderUpgradeab1e11111111111111111111111");

/// The `ProgramData` account the loader keeps for the program.
fn program_data_address() -> Address {
    Address::find_program_address(&[ID.as_ref()], &UPGRADEABLE_LOADER_ID).0
}

/// Install this program's `ProgramData` account naming `upgrade_authority`,
/// as a real deploy by that wallet would. The layout is a 4-byte tag, an
/// 8-byte slot, a 1-byte "has authority" flag, then the authority's address.
fn add_program_data(t: &mut Test, upgrade_authority: Address) {
    let mut data = vec![3, 0, 0, 0];
    data.extend_from_slice(&0u64.to_le_bytes());
    data.push(1);
    data.extend_from_slice(upgrade_authority.as_ref());
    t.set(
        program_data_address(),
        UPGRADEABLE_LOADER_ID,
        1_000_000_000,
        data,
    );
}

struct Setup {
    t: Test,
    payer: Address,
    new_account: Address,
    rent_vault: Address,
    rent_vault_config: Address,
}

/// A funded payer, a not-yet-created new account, and the two PDAs as empty
/// system accounts. The payer deployed the program, so it is the upgrade
/// authority and the only wallet that can set up the rent vault.
fn setup() -> Setup {
    let mut t = Test::new(ID, "quasar_pda_rent_payer");
    let payer = t.wallet(10_000_000_000);
    add_program_data(&mut t, payer);
    let new_account = t.set(Address::new_unique(), SYSTEM, 0, vec![]);
    let rent_vault = Address::find_program_address(&[b"rent_vault"], &ID).0;
    let rent_vault = t.set(rent_vault, SYSTEM, 0, vec![]);
    let rent_vault_config = Address::find_program_address(&[b"rent_vault_config"], &ID).0;
    let rent_vault_config = t.set(rent_vault_config, SYSTEM, 0, vec![]);
    Setup {
        t,
        payer,
        new_account,
        rent_vault,
        rent_vault_config,
    }
}

impl Setup {
    fn init_rent_vault(&mut self, payer: Address, fund_lamports: u64) -> Outcome {
        self.t
            .run(quasar_pda_rent_payer::init_rent_vault::instruction(
                (
                    payer,
                    self.rent_vault,
                    self.rent_vault_config,
                    program_data_address(),
                    SYSTEM,
                ),
                InitRentVaultArgs { fund_lamports },
            ))
    }

    fn create_new_account(&mut self, authority: Address) -> Outcome {
        self.t
            .run(quasar_pda_rent_payer::create_new_account::instruction(
                (
                    authority,
                    self.new_account,
                    self.rent_vault,
                    self.rent_vault_config,
                    SYSTEM,
                ),
                (),
            ))
    }
}

#[test]
fn init_rent_vault_funds_the_vault_pda() {
    let mut s = setup();

    s.init_rent_vault(s.payer, FUND_AMOUNT).succeeds();

    assert_eq!(s.t.lamports(&s.rent_vault), FUND_AMOUNT);
}

#[test]
fn create_new_account_is_paid_for_by_the_vault() {
    let mut s = setup();

    // Step 1: fund the rent vault.
    s.init_rent_vault(s.payer, FUND_AMOUNT).succeeds();

    // Step 2: create a new account funded by the vault. The new account is
    // an empty system account, which is the "not yet created" signer shape
    // the create_account CPI expects.
    s.create_new_account(s.payer).succeeds();

    // Verify the new account was created.
    let new_account_lamports = s.t.lamports(&s.new_account);
    assert_eq!(
        s.t.owner(&s.new_account),
        SYSTEM,
        "new account should be system-owned"
    );
    assert!(
        new_account_lamports > 0,
        "new account should have rent-exempt lamports"
    );
    assert_eq!(
        s.t.data(&s.new_account).len(),
        0,
        "new account should have zero data"
    );

    // Verify the vault paid for it.
    assert_eq!(
        s.t.lamports(&s.rent_vault),
        FUND_AMOUNT - new_account_lamports,
        "vault should have paid the new account's rent"
    );
}

/// PAYER, the upgrade authority, sets up and funds the vault. Mallory picks an address she holds the
/// keypair for and asks the vault to pay its rent. The new account would be an
/// ordinary System Program account that Mallory controls, so she could move
/// the lamports straight out and repeat until the vault is empty. Only the
/// vault's authority may spend from it.
#[test]
fn create_new_account_refuses_a_wallet_that_is_not_the_vault_authority() {
    let mut s = setup();
    let mallory = s.t.wallet(10_000_000_000);

    s.init_rent_vault(s.payer, FUND_AMOUNT).succeeds();

    s.create_new_account(mallory).fails(Error::HasOne);

    assert_eq!(
        s.t.lamports(&s.new_account),
        0,
        "the vault paid for Mallory's account"
    );
    assert_eq!(
        s.t.lamports(&s.rent_vault),
        FUND_AMOUNT,
        "lamports left the vault"
    );
}

/// The vault is set up once. A second `init_rent_vault` is refused even from
/// the upgrade authority, so the recorded authority never changes.
#[test]
fn init_rent_vault_cannot_be_called_twice() {
    let mut s = setup();

    s.init_rent_vault(s.payer, FUND_AMOUNT).succeeds();

    // Quasar 0.2's `init` leaves the check to the System Program, whose
    // `allocate` refuses an account that already holds data with
    // `SystemError::AccountAlreadyInUse`, custom error 0.
    const ACCOUNT_ALREADY_IN_USE: ProgramError = ProgramError::Custom(0);
    s.init_rent_vault(s.payer, 1).fails(ACCOUNT_ALREADY_IN_USE);
}

/// Maria (the payer) deployed the program, so she is its upgrade authority.
/// Before she has set up the vault, Mallory calls `init_rent_vault` to become
/// its authority. The vault is set up once, so if the first caller could do
/// it Mallory would own the vault and could take every lamport later sent to
/// it. Only the upgrade authority may set it up.
#[test]
fn only_the_upgrade_authority_can_set_up_the_rent_vault() {
    let mut s = setup();
    let mallory = s.t.wallet(10_000_000_000);

    s.init_rent_vault(mallory, FUND_AMOUNT)
        .fails(RentVaultError::NotUpgradeAuthority);
    assert!(
        s.t.data(&s.rent_vault_config).is_empty() && s.t.lamports(&s.rent_vault_config) == 0,
        "Mallory set up the vault"
    );

    // Maria sets up the vault and is recorded as its authority.
    s.init_rent_vault(s.payer, FUND_AMOUNT).succeeds();
    assert_eq!(
        s.t.read::<RentVaultConfig>(&s.rent_vault_config).authority,
        s.payer
    );
}
