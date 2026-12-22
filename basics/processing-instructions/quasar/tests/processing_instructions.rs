use quasar_lang::zeropod::ArrayString;
use quasar_processing_instructions::{GoToParkArgs, ID};
use quasar_test::{Outcome, Test};

fn go_to_park(height: u32, name: &str) -> Outcome {
    let mut t = Test::new(ID, "quasar_processing_instructions");
    let user = t.wallet(10_000_000_000);
    let args = GoToParkArgs {
        height,
        name: ArrayString::try_from(name).unwrap(),
    };
    t.run(quasar_processing_instructions::go_to_park::instruction(
        user, args,
    ))
}

#[test]
fn tall_visitor_is_allowed_on_the_ride() {
    let outcome = go_to_park(6, "Alice").succeeds();

    let logs = outcome.logs().join("\n");
    assert!(logs.contains("Welcome to the park!"), "should welcome");
    assert!(
        logs.contains("tall enough to ride"),
        "should say tall enough"
    );
}

#[test]
fn short_visitor_is_turned_away() {
    let outcome = go_to_park(3, "Bob").succeeds();

    let logs = outcome.logs().join("\n");
    assert!(logs.contains("Welcome to the park!"), "should welcome");
    assert!(
        logs.contains("NOT tall enough"),
        "should say not tall enough"
    );
}
