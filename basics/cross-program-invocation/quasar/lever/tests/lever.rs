use quasar_lang::{Address, zeropod::ArrayString};
use quasar_lever::{ID, PowerStatus, SwitchPowerArgs};
use quasar_test::{Outcome, Test};

const SYSTEM: Address = Address::new_from_array([0; 32]);

fn new_test() -> (Test, Address) {
    let t = Test::new(ID, "quasar_lever");
    let power = Address::find_program_address(&[b"power"], &ID).0;
    (t, power)
}

fn switch_power(t: &mut Test, power: Address, name: &str) -> Outcome {
    let args = SwitchPowerArgs {
        name: ArrayString::try_from(name).unwrap(),
    };
    t.run(quasar_lever::switch_power::instruction(power, args))
}

#[test]
fn initialize_creates_the_power_status_switched_off() {
    let (mut t, power) = new_test();
    let payer = t.wallet(10_000_000_000);
    t.set(power, SYSTEM, 0, vec![]);

    t.run(quasar_lever::initialize::instruction(
        (payer, power, SYSTEM),
        (),
    ))
    .succeeds();

    assert_eq!(t.data(&power).len(), 2, "discriminator + is_on");
    let state = t.read::<PowerStatus>(&power);
    assert!(!state.is_on, "power should be off initially");
}

#[test]
fn switch_power_turns_the_power_on() {
    let (mut t, power) = new_test();
    // Start with power off.
    t.account_at(power, &PowerStatus { is_on: false });

    let outcome = switch_power(&mut t, power, "Alice").succeeds();

    let logs = outcome.logs().join("\n");
    assert!(
        logs.contains("pulling the power switch"),
        "should log switch"
    );
    assert!(logs.contains("now on"), "should say power is on");
    // Verifies the wire format: the program logs the name it decoded.
    assert!(
        logs.contains("Alice"),
        "deserialised name should round-trip exactly; logs: {logs}"
    );

    let state = t.read::<PowerStatus>(&power);
    assert!(state.is_on, "power should now be on");
}

#[test]
fn switch_power_turns_the_power_off() {
    let (mut t, power) = new_test();
    // Start with power on.
    t.account_at(power, &PowerStatus { is_on: true });

    let outcome = switch_power(&mut t, power, "Bob").succeeds();

    let logs = outcome.logs().join("\n");
    assert!(logs.contains("now off"), "should say power is off");
    assert!(
        logs.contains("Bob"),
        "deserialised name should round-trip exactly; logs: {logs}"
    );

    let state = t.read::<PowerStatus>(&power);
    assert!(!state.is_on, "power should now be off");
}
