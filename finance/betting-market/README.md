# Betting Market

A parimutuel (pooled) betting market. An admin creates an event, adds its possible outcomes, and opens it to bets; bettors stake a token on the outcome they expect to win until betting closes. All stakes share one pool, and when the admin settles the event, losing stakes (minus a program fee) are split among winners in proportion to their stake.

[⚓ Anchor](./anchor)

Only the program's upgrade authority can create the config, the one account that names the admin. That wallet already controls the program's code, so this trusts nobody new; if anyone could call it, the first caller would become the admin and fix the stake token and the fee recipient for good.

See the [Anchor variant's README](./anchor/README.md) for the account model, payout math, and how to run the tests.
