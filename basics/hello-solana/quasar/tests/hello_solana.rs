use quasar_hello_solana::ID;
use quasar_test::Test;

#[test]
fn hello_logs_the_greeting() {
    let mut t = Test::new(ID, "quasar_hello_solana");
    let payer = t.wallet(10_000_000_000);

    let outcome = t
        .run(quasar_hello_solana::hello::instruction(payer, ()))
        .succeeds();

    // The program only logs; assert it emitted its greeting, not just that
    // the transaction succeeded.
    let logs = outcome.logs().join("\n");
    assert!(
        logs.contains("Hello, Solana!"),
        "expected the program to log its greeting, got:\n{logs}"
    );
}
