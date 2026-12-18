use quasar_hand::{ID, LEVER_PROGRAM_ID, PullLeverArgs};
use quasar_lang::{Address, zeropod::ArrayString};
use quasar_test::{Outcome, Test};

/// PowerStatus discriminator from the lever program.
const POWER_STATUS_DISCRIMINATOR: u8 = 1;

/// The lever program, built by `quasar build` in the sibling `lever` project.
const LEVER_SO: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../lever/target/deploy/quasar_lever.so"
);

/// Load the lever program next to the hand program. The harness loads
/// programs from this project's own target/deploy directory, so the lever
/// ELF is read from the lever project, and returns the power PDA.
fn load_lever(t: &mut Test) -> Address {
    let elf = std::fs::read(LEVER_SO).unwrap_or_else(|error| {
        panic!("{LEVER_SO}: {error}; run `quasar build` in ../lever first")
    });
    t.add_elf(LEVER_PROGRAM_ID, &elf);
    Address::find_program_address(&[b"power"], &LEVER_PROGRAM_ID).0
}

/// Install the lever's power account. Account data:
/// [discriminator: u8] [is_on: u8]
fn add_power_account(t: &mut Test, address: Address, is_on: bool) {
    t.set(
        address,
        LEVER_PROGRAM_ID,
        1_000_000_000,
        vec![POWER_STATUS_DISCRIMINATOR, u8::from(is_on)],
    );
}

fn pull_lever(t: &mut Test, power: Address, name: &str) -> Outcome {
    let args = PullLeverArgs {
        name: ArrayString::try_from(name).unwrap(),
    };
    t.run(quasar_hand::pull_lever::instruction(
        (power, LEVER_PROGRAM_ID),
        args,
    ))
}

#[test]
fn pull_lever_turns_the_power_on() {
    let mut t = Test::new(ID, "quasar_hand");
    let power = load_lever(&mut t);
    // Start with power off.
    add_power_account(&mut t, power, false);

    let outcome = pull_lever(&mut t, power, "Alice").succeeds();

    let logs = outcome.logs().join("\n");
    assert!(logs.contains("Hand is pulling"), "hand should log");
    assert!(
        logs.contains("pulling the power switch"),
        "lever should log"
    );
    assert!(logs.contains("now on"), "power should turn on");
    // Verifies the CPI wire format: the lever logs the name it decoded, so
    // a wrong encoding of either the inbound `pull_lever` payload or the CPI
    // to `switch_power` would corrupt it or fail the call.
    assert!(
        logs.contains("Alice"),
        "name should round-trip through hand -> lever CPI; logs: {logs}"
    );

    assert_eq!(t.data(&power)[1], 1, "power should be on");
}

#[test]
fn pull_lever_turns_the_power_off() {
    let mut t = Test::new(ID, "quasar_hand");
    let power = load_lever(&mut t);
    // Start with power on.
    add_power_account(&mut t, power, true);

    let outcome = pull_lever(&mut t, power, "Bob").succeeds();

    let logs = outcome.logs().join("\n");
    assert!(logs.contains("now off"), "power should turn off");
    assert!(
        logs.contains("Bob"),
        "name should round-trip through hand -> lever CPI; logs: {logs}"
    );

    assert_eq!(t.data(&power)[1], 0, "power should be off");
}
