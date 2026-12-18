# NFT Operations (Quasar)

Collection mint, NFT mint, and collection verification via Metaplex. The Quasar twin of the [Anchor](../anchor/) variant, sharing its program ID and instruction surface.

See also: the [repository catalog](../../../README.md).

## Major concepts

- A PDA at seeds `["authority"]` is the mint authority and update authority for the collection and every NFT.
- `create_collection` mints a **collection NFT**: it mints one token, creates the Metaplex metadata account (marked as a sized collection via `CollectionDetails`), and creates the master edition. Metadata `name`, `symbol`, and `uri` are instruction arguments, bounded to the Metaplex limits by their types (`ArrayString<32>`, `ArrayString<10>`, `ArrayString<200>`), so oversized values are rejected at instruction decoding.
- `mint_nft` mints an individual NFT the same way, with an unverified reference to the collection in its metadata.
- `verify_collection` verifies the NFT's collection membership through a `VerifySizedCollectionItem` CPI signed by the PDA authority.
- The metadata-creation CPI is built in the program (`src/instructions/mod.rs`) rather than with `quasar_metadata`'s helper, because the helper cannot encode creators, collection references, or sized-collection details. The master edition and the verification use `quasar_metadata::instructions`.
- The mints and their token accounts are created by the program (`src/instructions/mod.rs`) rather than with Quasar's `mint(..)` and `token(..)` constraints, because the `mint(..)` constraint cannot set a freeze authority.

## Who can verify

Every collection made through this program has the same Metaplex update authority, the program's `authority` account, so Metaplex alone cannot tell one collection's creator from another's. The `collection` account records the wallet that created each collection, and `verify_collection` only signs for that wallet. Anyone can still mint an NFT that names a collection; the reference stays unverified until the collection's creator verifies it.

## Setup

From `nft/operations/quasar/`:

```bash
quasar build
```

Prerequisites: [Quasar](https://quasar-lang.com/docs) CLI and [Agave](https://docs.anza.xyz/) toolchain (see `Quasar.toml`).

## Testing

Tests run the built program under [Mollusk](https://github.com/anza-xyz/mollusk) with the
`quasar-test` harness, so build it first:

```bash
quasar build
quasar test
```

The suite in `tests/` loads the Metaplex Token Metadata program from the fixture shared with the Anchor twin (`../anchor/tests/fixtures/mpl_token_metadata.so`) and exercises the full lifecycle: create the collection, mint an NFT into it, and verify membership, asserting token balances and metadata contents. No local validator.

## Usage

Read `src/` and `Quasar.toml`. Compare with the [Anchor](../anchor/) variant of the same example.
