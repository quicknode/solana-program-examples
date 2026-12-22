//! The list of extra accounts the hook needs, in the format of
//! `spl-tlv-account-resolution`. The Token Extensions Program reads the list
//! during a transfer, works out each account's address from its entry and
//! passes the accounts to the hook in the list's order.

use {
    quasar_lang::{prelude::*, wrapper::ProgramId},
    quasar_spl::prelude::*,
};

/// sha256("spl-transfer-hook-interface:execute")[:8], the type the Token
/// Extensions Program looks for in the account.
const EXECUTE_DISCRIMINATOR: [u8; 8] = [105, 37, 101, 197, 75, 251, 102, 26];

/// Wrapped SOL, the token the fee is charged in.
pub const WSOL_MINT: Address =
    Address::from_str_const("So11111111111111111111111111111111111111112");

/// The associated token program. Quasar 0.2.0 has no type for it.
pub struct AssociatedTokenProgram;

impl ProgramId for AssociatedTokenProgram {
    const ID: Address = Address::from_str_const("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL");
}

const EXTRA_ACCOUNT_COUNT: usize = 7;

/// A 1-byte kind, 32 bytes that say which account, a signer byte and a
/// writable byte.
const EXTRA_ACCOUNT_META_LENGTH: usize = 35;

/// The entries follow the list's 8-byte type, the 4-byte length of the rest
/// of the account, and a 4-byte count of entries.
const TYPE_END: usize = 8;
const LENGTH_END: usize = 12;
const COUNT_END: usize = 16;

pub const EXTRA_ACCOUNT_META_LIST_SIZE: usize =
    COUNT_END + EXTRA_ACCOUNT_COUNT * EXTRA_ACCOUNT_META_LENGTH;

/// Kinds of entry: an account at a fixed address, an account at a PDA of the
/// hook program, and an account at a PDA of the program at an account index
/// (the kind is 128 plus that index).
const KIND_FIXED_ADDRESS: u8 = 0;
const KIND_PDA_OF_HOOK_PROGRAM: u8 = 1;
const KIND_PDA_OF_PROGRAM_AT_INDEX: u8 = 128;

/// Kinds of seed. A literal is packed as `[1, length, bytes]` and the address
/// of the account at an index as `[3, index]`. The seeds of one entry follow
/// one another with no count in front, and zeros fill the rest of its 32
/// bytes.
const SEED_LITERAL: u8 = 1;
const SEED_ACCOUNT_ADDRESS: u8 = 3;

const DELEGATE_SEED: &[u8] = b"delegate";
const COUNTER_SEED: &[u8] = b"counter";

/// Indexes of accounts in the hook call. The first five are the same for
/// every transfer hook: the source token account, the mint, the destination
/// token account, the owner of the source and the list itself. The list's
/// entries are accounts 5 to 11.
const MINT_INDEX: u8 = 1;
const OWNER_INDEX: u8 = 3;
const WSOL_MINT_INDEX: u8 = 5;
const TOKEN_PROGRAM_INDEX: u8 = 6;
const ASSOCIATED_TOKEN_PROGRAM_INDEX: u8 = 7;
const DELEGATE_INDEX: u8 = 8;

/// The 32 bytes of an entry found from seeds: `packed_seeds`, then zeros.
fn seeds_config(packed_seeds: &[u8]) -> [u8; 32] {
    let mut config = [0u8; 32];
    config[..packed_seeds.len()].copy_from_slice(packed_seeds);
    config
}

/// The 32 bytes of an entry whose seeds are one literal and, when
/// `account_index` is given, the address of the account at that index.
fn literal_seeds_config(literal: &[u8], account_index: Option<u8>) -> [u8; 32] {
    let mut config = [0u8; 32];
    let literal_end = 2 + literal.len();
    config[0] = SEED_LITERAL;
    config[1] = literal.len() as u8;
    config[2..literal_end].copy_from_slice(literal);
    if let Some(account_index) = account_index {
        config[literal_end] = SEED_ACCOUNT_ADDRESS;
        config[literal_end + 1] = account_index;
    }
    config
}

/// The 32 bytes of an entry for the wrapped SOL associated token account of
/// the wallet at `wallet_index`. An associated token account's seeds are the
/// wallet, the token program and the mint.
fn wsol_token_account_config(wallet_index: u8) -> [u8; 32] {
    seeds_config(&[
        SEED_ACCOUNT_ADDRESS,
        wallet_index,
        SEED_ACCOUNT_ADDRESS,
        TOKEN_PROGRAM_INDEX,
        SEED_ACCOUNT_ADDRESS,
        WSOL_MINT_INDEX,
    ])
}

/// Write the list into a new ExtraAccountMetaList account of
/// `EXTRA_ACCOUNT_META_LIST_SIZE` bytes.
pub fn write_extra_account_metas(data: &mut [u8]) {
    data[..TYPE_END].copy_from_slice(&EXECUTE_DISCRIMINATOR);
    let length_after_header = (EXTRA_ACCOUNT_META_LIST_SIZE - LENGTH_END) as u32;
    data[TYPE_END..LENGTH_END].copy_from_slice(&length_after_header.to_le_bytes());
    data[LENGTH_END..COUNT_END].copy_from_slice(&(EXTRA_ACCOUNT_COUNT as u32).to_le_bytes());

    let kind_associated_token_account =
        KIND_PDA_OF_PROGRAM_AT_INDEX + ASSOCIATED_TOKEN_PROGRAM_INDEX;
    // (kind, which account, is writable). The hook needs none of them to sign.
    let metas: [(u8, [u8; 32], bool); EXTRA_ACCOUNT_COUNT] = [
        // 5: the wrapped SOL mint
        (KIND_FIXED_ADDRESS, WSOL_MINT.to_bytes(), false),
        // 6: the Classic Token Program, which wrapped SOL belongs to
        (KIND_FIXED_ADDRESS, Token::ID.to_bytes(), false),
        // 7: the associated token program
        (
            KIND_FIXED_ADDRESS,
            AssociatedTokenProgram::ID.to_bytes(),
            false,
        ),
        // 8: the delegate
        (
            KIND_PDA_OF_HOOK_PROGRAM,
            literal_seeds_config(DELEGATE_SEED, None),
            true,
        ),
        // 9: the delegate's wrapped SOL token account, which collects the fees
        (
            kind_associated_token_account,
            wsol_token_account_config(DELEGATE_INDEX),
            true,
        ),
        // 10: the wrapped SOL token account of the owner, who pays the fee
        (
            kind_associated_token_account,
            wsol_token_account_config(OWNER_INDEX),
            true,
        ),
        // 11: the mint's counter
        (
            KIND_PDA_OF_HOOK_PROGRAM,
            literal_seeds_config(COUNTER_SEED, Some(MINT_INDEX)),
            true,
        ),
    ];

    let (entries, _) = data[COUNT_END..].as_chunks_mut::<EXTRA_ACCOUNT_META_LENGTH>();
    for (entry, (kind, config, is_writable)) in entries.iter_mut().zip(metas) {
        entry[0] = kind;
        entry[1..33].copy_from_slice(&config);
        entry[33] = false as u8; // is_signer
        entry[34] = is_writable as u8;
    }
}
