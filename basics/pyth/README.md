# Pyth Price Feeds

[Pyth](https://pyth.network/) is an oracle that publishes low-latency market data from institutional sources [onchain](https://solana.com/docs/terminology#onchain). You can use it to read real-world asset prices from Solana [programs](https://solana.com/docs/terminology#program).

Each asset's price lives in its own Solana [account](https://solana.com/docs/terminology#account) - a **price feed**.

For example, the SOL/USD price feed on mainnet lives at `H6ARHf6YXhGYeQfUzQNGk6rDNnLBQKrenN712K4AQJEG`.

You can find more feeds in the [Pyth feed list](https://pyth.network/price-feeds?cluster=mainnet-beta).

To use a feed, pass its account into your [instruction handler](https://solana.com/docs/terminology#instruction-handler)'s context, then read the account's data. A feed contains:

- A price.
- A confidence interval.
- An exponent.

See the [Pyth Solana docs](https://docs.pyth.network/price-feeds/core/use-real-time-data/pull-integration/solana) for the full data layout and integration guide.

## What the programs check before reading a price

- The account is owned by the Pyth Receiver program.
- The account is a `PriceUpdateV2` (its first 8 bytes are that account type's discriminator).
- The update is fully verified. Anyone can post a price update with fewer guardian signatures than a quorum, and the receiver stores it with the verification level `Partial`. The programs read only updates with the level `Full`.
- The price is no more than 60 seconds old.
