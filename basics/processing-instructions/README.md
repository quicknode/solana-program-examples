# Custom Instruction Data

Pass your own custom [instruction](https://solana.com/docs/terminology#instruction) data to a [program](https://solana.com/docs/terminology#program). The client and the program must agree on how that data is serialized.

[Anchor](https://solana.com/docs/terminology#anchor) and Quasar handle serialization for you: an instruction handler's arguments are its instruction data, and the IDL tells clients how to encode them.
