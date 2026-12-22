# PDA Rent-Payer

Use a [PDA](https://solana.com/docs/terminology#program-derived-address-pda) to pay [rent](https://solana.com/docs/terminology#rent) for a new [account](https://solana.com/docs/terminology#account).

Accounts on Solana are created under ownership of the System Program when you transfer [lamports](https://solana.com/docs/terminology#lamport) to them, so you can pay for a new account simply by transferring lamports from your PDA to the new account's public key.

## Who can spend from the vault

`init_rent_vault` sets the vault up once. It records the calling wallet as the vault's authority in a `RentVaultConfig` account and transfers the first lamports into the vault. Only the program's upgrade authority can call it. The program reads that wallet from its `ProgramData` account, which the caller passes as `program_data`. The upgrade authority already controls the program's code, so this trusts nobody new. Otherwise the first wallet to call after deployment would become the vault's authority for good. Anyone can add more lamports later with a plain transfer to the vault's address.

`create_new_account` needs the authority's signature. The account it creates is an ordinary System Program account, and whoever holds its keypair can move the lamports out of it. If any wallet could call `create_new_account`, any wallet could empty the vault one new account at a time.
