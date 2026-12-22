use {
    quasar_lang::{Address, ProgramError, client::Instruction, wrapper::ProgramId},
    quasar_spl::prelude::Token2022,
    quasar_test::Test,
    quasar_transfer_hook_switch::{ExecuteArgs, ID, SwitchArgs},
    solana_program_pack::Pack,
    spl_token_interface::state::{Account as TokenAccount, AccountState},
};

// Deterministic addresses keep tests independent of discovery order.
const SYSTEM: Address = Address::new_from_array([0; 32]);
const ADMIN: Address = Address::new_from_array([1; 32]);
const NEW_ADMIN: Address = Address::new_from_array([2; 32]);
const WALLET: Address = Address::new_from_array([3; 32]);
const MINT: Address = Address::new_from_array([4; 32]);
const SOURCE_TOKEN: Address = Address::new_from_array([5; 32]);
const DEST_TOKEN: Address = Address::new_from_array([6; 32]);

/// (admin_config, extra_account_metas_list, wallet_switch) PDAs. The program
/// derives these with raw seed literals, so the test mirrors the derivation.
fn pdas() -> (Address, Address, Address) {
    let (admin_config, _) = Address::find_program_address(&[b"admin-config"], &ID);
    let (meta_list, _) =
        Address::find_program_address(&[b"extra-account-metas", MINT.as_ref()], &ID);
    (admin_config, meta_list, switch_of(&WALLET))
}

/// The switch PDA of `wallet`.
fn switch_of(wallet: &Address) -> Address {
    Address::find_program_address(&[wallet.as_ref()], &ID).0
}

/// The loader that owns every upgradeable program and its `ProgramData`
/// account.
const UPGRADEABLE_LOADER_ID: Address =
    Address::from_str_const("BPFLoaderUpgradeab1e11111111111111111111111");

/// The `ProgramData` account the loader keeps for this program.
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

/// Adds `key` as an empty system account unless the test already has it:
/// every account an instruction names must exist.
fn touch(t: &mut Test, key: Address) {
    if !t.state().iter().any(|(known, ..)| *known == key) {
        t.set(key, SYSTEM, 0, vec![]);
    }
}

fn add_wallet(t: &mut Test, key: Address) {
    t.set(key, SYSTEM, 10_000_000_000, vec![]);
}

/// The program, with `SOURCE_TOKEN` a Token-2022 token account of `MINT`
/// owned by `WALLET`, and the other accounts the instructions name.
fn setup() -> Test {
    let mut t = Test::new(ID, "quasar_transfer_hook_switch");
    let mut data = vec![0; TokenAccount::LEN];
    TokenAccount {
        mint: MINT,
        owner: WALLET,
        state: AccountState::Initialized,
        ..TokenAccount::default()
    }
    .pack_into_slice(&mut data);
    let lamports = t.rent(TokenAccount::LEN);
    t.set(SOURCE_TOKEN, Token2022::ID, lamports, data);
    for key in [WALLET, MINT, DEST_TOKEN] {
        touch(&mut t, key);
    }
    t
}

fn configure_admin(t: &mut Test, admin: Address, new_admin: Address) -> Instruction {
    let (admin_config, _, _) = pdas();
    touch(t, admin_config);
    touch(t, new_admin);
    let accounts = (
        admin,
        new_admin,
        admin_config,
        program_data_address(),
        SYSTEM,
    );
    quasar_transfer_hook_switch::configure_admin::instruction(accounts, ())
}

fn initialize_extra_account_metas_list(t: &mut Test, payer: Address) -> Instruction {
    let (_, meta_list, _) = pdas();
    touch(t, meta_list);
    let accounts = (payer, MINT, meta_list, SYSTEM);
    quasar_transfer_hook_switch::initialize_extra_account_metas_list::instruction(accounts, ())
}

fn switch(
    t: &mut Test,
    admin: Address,
    wallet: Address,
    admin_config: Address,
    wallet_switch: Address,
    on: u8,
) -> Instruction {
    touch(t, wallet);
    touch(t, admin_config);
    touch(t, wallet_switch);
    let accounts = (admin, wallet, admin_config, wallet_switch, SYSTEM);
    quasar_transfer_hook_switch::switch::instruction(accounts, SwitchArgs { on })
}

/// The hook as Token Extensions calls it, with `wallet` as the transfer
/// authority and `wallet_switch` as the resolved extra account.
fn hook_instruction(
    t: &mut Test,
    wallet: Address,
    meta_list: Address,
    wallet_switch: Address,
) -> Instruction {
    touch(t, wallet);
    touch(t, meta_list);
    touch(t, wallet_switch);
    let accounts = (
        SOURCE_TOKEN,
        MINT,
        DEST_TOKEN,
        wallet,
        meta_list,
        wallet_switch,
    );
    quasar_transfer_hook_switch::transfer_hook::instruction(accounts, ExecuteArgs { amount: 100 })
}

#[test]
fn transfer_switch_gates_transfers_per_wallet() {
    let mut t = setup();
    add_wallet(&mut t, ADMIN);
    add_wallet(&mut t, NEW_ADMIN);
    let (admin_config, meta_list, wallet_switch) = pdas();

    // 1. Configure admin: the upgrade authority installs NEW_ADMIN as the admin.
    add_program_data(&mut t, ADMIN);
    let ix = configure_admin(&mut t, ADMIN, NEW_ADMIN);
    t.run(ix).succeeds();

    // 2. Initialize the extra account metas list.
    let ix = initialize_extra_account_metas_list(&mut t, ADMIN);
    t.run(ix).succeeds();

    // 3. Turn the switch ON for the wallet (NEW_ADMIN is now the admin).
    let ix = switch(&mut t, NEW_ADMIN, WALLET, admin_config, wallet_switch, 1);
    t.run(ix).succeeds();

    // 4. Transfer hook with the switch ON succeeds.
    let ix = hook_instruction(&mut t, WALLET, meta_list, wallet_switch);
    t.run(ix).succeeds();

    // 5. Turn the switch OFF.
    let ix = switch(&mut t, NEW_ADMIN, WALLET, admin_config, wallet_switch, 0);
    t.run(ix).succeeds();

    // 6. Transfer hook with the switch OFF is rejected.
    let ix = hook_instruction(&mut t, WALLET, meta_list, wallet_switch);
    t.run(ix).fails(ProgramError::InvalidArgument);
}

/// Mallory is an ordinary wallet whose switch the admin turned ON. Her
/// `wallet_switch` account has the same layout as the admin config: a public
/// key followed by a non-zero byte. She passes it as `admin_config` to pose as
/// the admin and turn ON the switch of a wallet the admin turned OFF. Only the
/// program's admin config account may authorize a switch.
#[test]
fn switch_refuses_an_admin_config_that_is_not_the_admin_config_account() {
    const MALLORY: Address = Address::new_from_array([7; 32]);

    let mut t = setup();
    add_wallet(&mut t, ADMIN);
    add_wallet(&mut t, NEW_ADMIN);
    add_wallet(&mut t, MALLORY);
    let (admin_config, meta_list, wallet_switch) = pdas();
    let mallory_switch = switch_of(&MALLORY);

    add_program_data(&mut t, ADMIN);
    let ix = configure_admin(&mut t, ADMIN, NEW_ADMIN);
    t.run(ix).succeeds();
    let ix = initialize_extra_account_metas_list(&mut t, ADMIN);
    t.run(ix).succeeds();

    // The admin allows Mallory to transfer and blocks WALLET.
    let ix = switch(&mut t, NEW_ADMIN, MALLORY, admin_config, mallory_switch, 1);
    t.run(ix).succeeds();
    let ix = switch(&mut t, NEW_ADMIN, WALLET, admin_config, wallet_switch, 0);
    t.run(ix).succeeds();

    // Mallory signs as "admin" and presents her own switch account as the
    // admin config.
    let ix = switch(&mut t, MALLORY, WALLET, mallory_switch, wallet_switch, 1);
    t.run(ix).fails(ProgramError::InvalidSeeds);

    // WALLET is still blocked.
    let ix = hook_instruction(&mut t, WALLET, meta_list, wallet_switch);
    t.run(ix).fails(ProgramError::InvalidArgument);
}

/// Maria (NEW_ADMIN) turned WALLET's switch off, so WALLET's tokens should not
/// move. Mallory controls WALLET and a second wallet whose switch is on. She
/// approves the second wallet as a delegate for WALLET's tokens and has it
/// sign the transfer. The switch that counts is the one of the wallet that
/// owns the tokens, so the hook refuses whichever switch the delegate names.
#[test]
fn hook_refuses_a_delegate_when_the_token_owner_switch_is_off() {
    const DELEGATE: Address = Address::new_from_array([8; 32]);

    let mut t = setup();
    add_wallet(&mut t, ADMIN);
    add_wallet(&mut t, NEW_ADMIN);
    let (admin_config, meta_list, wallet_switch) = pdas();
    let delegate_switch = switch_of(&DELEGATE);

    add_program_data(&mut t, ADMIN);
    let ix = configure_admin(&mut t, ADMIN, NEW_ADMIN);
    t.run(ix).succeeds();
    let ix = initialize_extra_account_metas_list(&mut t, ADMIN);
    t.run(ix).succeeds();

    // The extra account list tells Token Extensions to derive the switch
    // from the owner stored in the source token account: an account data
    // seed (type 4) on account 0, 32 bytes from offset 32.
    assert_eq!(t.data(&meta_list)[17..21], [4, 0, 32, 32]);

    let ix = switch(&mut t, NEW_ADMIN, WALLET, admin_config, wallet_switch, 0);
    t.run(ix).succeeds();
    let ix = switch(
        &mut t,
        NEW_ADMIN,
        DELEGATE,
        admin_config,
        delegate_switch,
        1,
    );
    t.run(ix).succeeds();

    // The delegate is the transfer authority and names its own switch.
    let ix = hook_instruction(&mut t, DELEGATE, meta_list, delegate_switch);
    t.run(ix).fails(ProgramError::InvalidSeeds);

    // The delegate names WALLET's switch, which is off.
    let ix = hook_instruction(&mut t, DELEGATE, meta_list, wallet_switch);
    t.run(ix).fails(ProgramError::InvalidArgument);

    // Once the admin turns WALLET's switch on, the delegate may transfer.
    let ix = switch(&mut t, NEW_ADMIN, WALLET, admin_config, wallet_switch, 1);
    t.run(ix).succeeds();
    let ix = hook_instruction(&mut t, DELEGATE, meta_list, wallet_switch);
    t.run(ix).succeeds();
}

/// ADMIN deployed the program, so it is the program's upgrade authority.
/// Before it has named an admin, Mallory calls `configure_admin` to name her
/// second wallet. If the first caller could name the admin, Mallory would
/// control every wallet's switch. Only the upgrade authority may name the
/// first admin.
#[test]
fn configure_admin_refuses_a_first_caller_that_is_not_the_upgrade_authority() {
    const MALLORY: Address = Address::new_from_array([9; 32]);
    const MALLORY_SECOND_WALLET: Address = Address::new_from_array([10; 32]);

    let mut t = setup();
    add_wallet(&mut t, ADMIN);
    add_wallet(&mut t, NEW_ADMIN);
    add_wallet(&mut t, MALLORY);
    add_wallet(&mut t, MALLORY_SECOND_WALLET);
    let (admin_config, _, wallet_switch) = pdas();
    add_program_data(&mut t, ADMIN);

    let ix = configure_admin(&mut t, MALLORY, MALLORY_SECOND_WALLET);
    t.run(ix).fails(ProgramError::IncorrectAuthority);
    // The harness needs every named account to exist, so the admin config
    // starts as an empty system account; Mallory must not have created it.
    assert!(
        t.owner(&admin_config) == SYSTEM && t.data(&admin_config).is_empty(),
        "Mallory created the admin config"
    );

    // The upgrade authority names NEW_ADMIN as admin.
    let ix = configure_admin(&mut t, ADMIN, NEW_ADMIN);
    t.run(ix).succeeds();

    // Mallory's second wallet cannot turn a switch on, and the admin can.
    let ix = switch(
        &mut t,
        MALLORY_SECOND_WALLET,
        WALLET,
        admin_config,
        wallet_switch,
        1,
    );
    t.run(ix).fails(ProgramError::IllegalOwner);
    let ix = switch(&mut t, NEW_ADMIN, WALLET, admin_config, wallet_switch, 1);
    t.run(ix).succeeds();
}
