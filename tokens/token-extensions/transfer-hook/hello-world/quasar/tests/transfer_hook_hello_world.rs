use {
    quasar_lang::{
        Address,
        client::{AccountMeta, Instruction},
        wrapper::ProgramId,
    },
    quasar_spl::prelude::Token2022,
    quasar_test::Test,
    quasar_transfer_hook_hello_world::{ExecuteArgs, ID, InitializeArgs},
    spl_discriminator::{ArrayDiscriminator, SplDiscriminate},
    spl_tlv_account_resolution::{account::ExtraAccountMeta, state::ExtraAccountMetaList},
    spl_type_length_value::state::TlvStateBorrowed,
};

// Deterministic addresses keep tests independent of discovery order.
const SYSTEM: Address = Address::new_from_array([0; 32]);
const PAYER: Address = Address::new_from_array([1; 32]);
const MINT: Address = Address::new_from_array([2; 32]);
const SOURCE_TOKEN: Address = Address::new_from_array([3; 32]);
const DESTINATION_TOKEN: Address = Address::new_from_array([4; 32]);
const OWNER: Address = Address::new_from_array([5; 32]);

/// ExtraAccountMetaList PDA. The program derives it with raw seed literals,
/// so the test mirrors the derivation directly.
fn meta_list_pda() -> Address {
    Address::find_program_address(&[b"extra-account-metas", MINT.as_ref()], &ID).0
}

/// The program and Token-2022, with `PAYER` funded.
fn setup() -> Test {
    let mut t = Test::new(ID, "quasar_transfer_hook_hello_world");
    t.add_elf(Token2022::ID, mollusk_svm_programs_token::token2022::ELF);
    t.set(PAYER, SYSTEM, 10_000_000_000, vec![]);
    t
}

#[test]
fn initialize_creates_a_mint_with_the_transfer_hook_extension() {
    let mut t = setup();
    // The mint signs for its own creation; it holds nothing yet.
    t.set(MINT, SYSTEM, 0, vec![]);

    let accounts = (PAYER, MINT, Token2022::ID, SYSTEM);
    t.run(quasar_transfer_hook_hello_world::initialize::instruction(
        accounts,
        InitializeArgs { decimals: 2 },
    ))
    .succeeds();

    // The mint is now owned by Token-2022 and sized for the extension TLV.
    assert_eq!(t.owner(&MINT), Token2022::ID);
    assert_eq!(t.data(&MINT).len(), 234);
}

#[test]
fn initialize_extra_account_meta_list_creates_the_pda() {
    let mut t = setup();
    // The mint does not need to exist for PDA derivation, just an address.
    t.set(MINT, SYSTEM, 0, vec![]);
    let meta_list = t.set(meta_list_pda(), SYSTEM, 0, vec![]);

    let accounts = (PAYER, meta_list, MINT, SYSTEM);
    t.run(
        quasar_transfer_hook_hello_world::initialize_extra_account_meta_list::instruction(
            accounts,
            (),
        ),
    )
    .succeeds();
}

/// The instruction the Token Extensions program sends a transfer hook. Its
/// discriminator is the type of the list's entry in the account.
struct Execute;

impl SplDiscriminate for Execute {
    const SPL_DISCRIMINATOR: ArrayDiscriminator =
        ArrayDiscriminator::new([105, 37, 101, 197, 75, 251, 102, 26]);
}

/// Read an ExtraAccountMetaList account with `spl-tlv-account-resolution`,
/// the crate the Token Extensions program reads it with during a transfer.
fn decode_extra_account_metas(data: &[u8]) -> Vec<ExtraAccountMeta> {
    assert_eq!(
        Execute::SPL_DISCRIMINATOR,
        ArrayDiscriminator::new_with_hash_input("spl-transfer-hook-interface:execute"),
    );
    let state = TlvStateBorrowed::unpack(data).expect("the account is not a list of entries");
    let metas = ExtraAccountMetaList::unpack_with_tlv_state::<Execute>(&state)
        .expect("the account holds no list for the transfer hook instruction")
        .to_vec();
    assert_eq!(
        data.len(),
        ExtraAccountMetaList::size_of(metas.len()).unwrap(),
        "the account is not the size of its list"
    );
    metas
}

/// The hook needs no extra accounts, so the list the Token Extensions
/// program reads during a transfer must decode as empty, as the Anchor
/// version's does.
#[test]
fn extra_account_meta_list_decodes_to_an_empty_list() {
    let mut t = setup();
    t.set(MINT, SYSTEM, 0, vec![]);
    let meta_list = t.set(meta_list_pda(), SYSTEM, 0, vec![]);
    t.run(
        quasar_transfer_hook_hello_world::initialize_extra_account_meta_list::instruction(
            (PAYER, meta_list, MINT, SYSTEM),
            (),
        ),
    )
    .succeeds();

    let metas = decode_extra_account_metas(t.data(&meta_list));
    assert!(metas.is_empty());
}

#[test]
fn transfer_hook_logs_and_succeeds() {
    let mut t = setup();
    t.set(OWNER, SYSTEM, 10_000_000_000, vec![]);
    for key in [SOURCE_TOKEN, MINT, DESTINATION_TOKEN, meta_list_pda()] {
        t.set(key, SYSTEM, 0, vec![]);
    }

    let accounts = (
        SOURCE_TOKEN,
        MINT,
        DESTINATION_TOKEN,
        OWNER,
        meta_list_pda(),
    );
    t.run(
        quasar_transfer_hook_hello_world::transfer_hook::instruction(
            accounts,
            ExecuteArgs { amount: 1 },
        ),
    )
    .succeeds();
}

/// A Token-2022 instruction with the given accounts, `(address, signer, writable)`.
fn token_2022(accounts: &[(Address, bool, bool)], data: Vec<u8>) -> Instruction {
    let accounts = accounts
        .iter()
        .map(|&(key, signer, writable)| match writable {
            true => AccountMeta::new(key, signer),
            false => AccountMeta::new_readonly(key, signer),
        })
        .collect();
    Instruction::new_with_bytes(Token2022::ID, &data, accounts)
}

/// Creates a token account of `MINT` held by `OWNER` at `key`. Accounts of a
/// mint with a transfer hook carry the TransferHookAccount extension:
/// 165 base bytes, the account type, then a 4-byte TLV header and its 1 byte.
fn add_token_account(t: &mut Test, key: Address) {
    let len = 165 + 1 + 4 + 1;
    let lamports = t.rent(len);
    t.set(key, Token2022::ID, lamports, vec![0; len]);
    // InitializeAccount3 (18): the owner after the tag.
    let mut data = vec![18];
    data.extend_from_slice(OWNER.as_ref());
    t.run(token_2022(
        &[(key, false, true), (MINT, false, false)],
        data,
    ))
    .succeeds();
}

/// Token-2022 calls the hook during `transfer_checked`, with the 8-byte
/// Execute discriminator. The hook runs, logs, and the transfer completes.
#[test]
fn transfer_checked_runs_the_hook() {
    let mut t = setup();
    t.set(MINT, SYSTEM, 0, vec![]);
    t.run(quasar_transfer_hook_hello_world::initialize::instruction(
        (PAYER, MINT, Token2022::ID, SYSTEM),
        InitializeArgs { decimals: 2 },
    ))
    .succeeds();
    let meta_list = t.set(meta_list_pda(), SYSTEM, 0, vec![]);
    t.run(
        quasar_transfer_hook_hello_world::initialize_extra_account_meta_list::instruction(
            (PAYER, meta_list, MINT, SYSTEM),
            (),
        ),
    )
    .succeeds();
    t.set(OWNER, SYSTEM, 10_000_000_000, vec![]);
    add_token_account(&mut t, SOURCE_TOKEN);
    add_token_account(&mut t, DESTINATION_TOKEN);
    // MintTo (7): 100 tokens to the source, signed by the mint authority.
    let mut mint_to = vec![7];
    mint_to.extend_from_slice(&100u64.to_le_bytes());
    t.run(token_2022(
        &[
            (MINT, false, true),
            (SOURCE_TOKEN, false, true),
            (PAYER, true, false),
        ],
        mint_to,
    ))
    .succeeds();

    // TransferChecked (12): amount, decimals. Token-2022 finds the hook
    // program and its ExtraAccountMetaList among the accounts passed.
    let mut transfer = vec![12];
    transfer.extend_from_slice(&40u64.to_le_bytes());
    transfer.push(2);
    let logs = t
        .run(token_2022(
            &[
                (SOURCE_TOKEN, false, true),
                (MINT, false, false),
                (DESTINATION_TOKEN, false, true),
                (OWNER, true, false),
                (meta_list, false, false),
                (ID, false, false),
            ],
            transfer,
        ))
        .succeeds()
        .logs();
    assert!(
        logs.iter()
            .any(|line| line.contains("Hello Transfer Hook!")),
        "the hook did not run: {logs:#?}"
    );
    // The amount is the u64 at offset 64 of a token account.
    let amount =
        |t: &Test, key: &Address| u64::from_le_bytes(t.data(key)[64..72].try_into().unwrap());
    assert_eq!(amount(&t, &SOURCE_TOKEN), 60);
    assert_eq!(amount(&t, &DESTINATION_TOKEN), 40);
}
