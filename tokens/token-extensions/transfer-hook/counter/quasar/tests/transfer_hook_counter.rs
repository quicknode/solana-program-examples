use {
    quasar_lang::{
        Address, ProgramError,
        client::{AccountMeta, Instruction},
        wrapper::ProgramId,
    },
    quasar_spl::prelude::Token2022,
    quasar_test::Test,
    quasar_transfer_hook_counter::{ExecuteArgs, ID, TransferError},
    spl_discriminator::{ArrayDiscriminator, SplDiscriminate},
    spl_tlv_account_resolution::{
        account::ExtraAccountMeta, seeds::Seed, state::ExtraAccountMetaList,
    },
    spl_type_length_value::state::TlvStateBorrowed,
};

// Deterministic addresses keep tests independent of discovery order.
const SYSTEM: Address = Address::new_from_array([0; 32]);
const PAYER: Address = Address::new_from_array([1; 32]);
const MINT: Address = Address::new_from_array([2; 32]);
const SOURCE_TOKEN: Address = Address::new_from_array([3; 32]);
const DESTINATION_TOKEN: Address = Address::new_from_array([4; 32]);
const OWNER: Address = Address::new_from_array([5; 32]);

/// The program, with `PAYER` funded and the other wallets present.
fn setup() -> Test {
    let mut t = Test::new(ID, "quasar_transfer_hook_counter");
    t.set(PAYER, SYSTEM, 10_000_000_000, vec![]);
    for key in [MINT, DESTINATION_TOKEN, OWNER] {
        t.set(key, SYSTEM, 0, vec![]);
    }
    t
}

/// Install `SOURCE_TOKEN` as a Token Extensions token account of `MINT` owned
/// by `owner`. `transferring` is the flag the Token Extensions program sets
/// on the account for the length of a transfer, and clears afterwards.
fn add_source_token(t: &mut Test, owner: Address, transferring: bool) {
    // 165 base bytes: mint, owner, amount, delegate, state, and the rest.
    let mut data = vec![0u8; 165];
    data[..32].copy_from_slice(MINT.as_ref());
    data[32..64].copy_from_slice(owner.as_ref());
    data[108] = 1; // state: initialized
    data.push(2); // account type: token account
    // TransferHookAccount extension: type 15, length 1, the flag.
    data.extend_from_slice(&[15, 0, 1, 0, transferring as u8]);
    t.set(SOURCE_TOKEN, Token2022::ID, 1_000_000_000, data);
}

/// (extra_account_meta_list, counter) PDAs for `mint`. Each token has its own
/// counter. The program derives these with
/// raw seed literals, so the test mirrors the derivation directly.
fn pdas_for(mint: Address) -> (Address, Address) {
    let (meta_list, _) =
        Address::find_program_address(&[b"extra-account-metas", mint.as_ref()], &ID);
    let (counter, _) = Address::find_program_address(&[b"counter", mint.as_ref()], &ID);
    (meta_list, counter)
}

fn pdas() -> (Address, Address) {
    pdas_for(MINT)
}

/// The `initialize_extra_account_meta_list` instruction for `mint`, with the
/// PDAs it creates added to the test as empty accounts.
fn initialize_instruction(t: &mut Test, mint: Address) -> Instruction {
    let (meta_list, counter) = pdas_for(mint);
    t.set(meta_list, SYSTEM, 0, vec![]);
    t.set(counter, SYSTEM, 0, vec![]);
    let accounts = (PAYER, meta_list, mint, counter, SYSTEM);
    quasar_transfer_hook_counter::initialize_extra_account_meta_list::instruction(accounts, ())
}

fn initialize(t: &mut Test) -> (Address, Address) {
    let instruction = initialize_instruction(t, MINT);
    t.run(instruction).succeeds();
    pdas()
}

fn transfer_hook(meta_list: Address, counter: Address) -> Instruction {
    let accounts = (
        SOURCE_TOKEN,
        MINT,
        DESTINATION_TOKEN,
        OWNER,
        meta_list,
        counter,
    );
    quasar_transfer_hook_counter::transfer_hook::instruction(accounts, ExecuteArgs { amount: 1 })
}

fn count(t: &Test, counter: &Address) -> u64 {
    u64::from_le_bytes(t.data(counter)[8..16].try_into().unwrap())
}

#[test]
fn initialize_creates_meta_list_and_counter() {
    let mut t = setup();
    initialize(&mut t);
}

#[test]
fn transfer_hook_increments_counter() {
    let mut t = setup();
    let (meta_list, counter) = initialize(&mut t);

    add_source_token(&mut t, OWNER, true);
    t.run(transfer_hook(meta_list, counter)).succeeds();

    // Layout is [8-byte header][u64 counter]; the byte offset is the point of
    // this program, so check the bytes directly.
    assert_eq!(
        count(&t, &counter),
        1,
        "counter should be 1 after one transfer"
    );
}

/// Mallory calls the hook directly and passes the mint's ExtraAccountMetaList
/// where the counter belongs. The hook adds one to the bytes it treats as the
/// count, which in that account is the length of the list, and the Token
/// Extensions program can then no longer read the list: every transfer of the
/// mint fails from then on. The hook must refuse any account but the counter.
#[test]
fn hook_refuses_a_counter_account_that_is_not_the_counter() {
    let mut t = setup();
    let (meta_list, _) = initialize(&mut t);
    let meta_list_before = t.data(&meta_list).to_vec();

    add_source_token(&mut t, OWNER, true);
    // The hook does not read this account, so any address will do.
    let unread = t.set(Address::new_from_array([9; 32]), SYSTEM, 0, vec![]);
    t.run(transfer_hook(unread, meta_list))
        .fails(ProgramError::InvalidSeeds);

    assert_eq!(
        t.data(&meta_list),
        meta_list_before,
        "the mint's ExtraAccountMetaList was overwritten"
    );
}

/// Two tokens use this hook program. With one counter shared by the whole
/// program, whoever set up their token first owned the only counter: setting
/// up a second token failed because the counter already existed, so no other
/// token could ever use the program. Each token now has its own counter.
#[test]
fn a_second_token_sets_up_its_own_counter() {
    const SECOND_MINT: Address = Address::new_from_array([6; 32]);
    let mut t = setup();
    t.set(SECOND_MINT, SYSTEM, 0, vec![]);

    let (_, first_counter) = pdas_for(MINT);
    let (_, second_counter) = pdas_for(SECOND_MINT);
    assert_ne!(first_counter, second_counter);

    let first = initialize_instruction(&mut t, MINT);
    t.run(first).succeeds();
    let second = initialize_instruction(&mut t, SECOND_MINT);
    t.run(second).succeeds();
    assert_eq!(t.owner(&second_counter), ID);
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

/// During a transfer the Token Extensions program reads the mint's
/// ExtraAccountMetaList to work out which counter to pass the hook. The list
/// must decode to the counter seeds the Anchor version of this program
/// stores: "counter", then the address of account 1, which is the mint.
#[test]
fn extra_account_meta_list_decodes_to_the_counter_seeds() {
    let mut t = setup();
    let (meta_list, _) = initialize(&mut t);

    let metas = decode_extra_account_metas(t.data(&meta_list));
    assert_eq!(metas.len(), 1);
    // 1: an account of this program, found from seeds.
    assert_eq!(metas[0].discriminator, 1);
    assert_eq!(
        Seed::unpack_address_config(&metas[0].address_config).unwrap(),
        vec![
            Seed::Literal {
                bytes: b"counter".to_vec()
            },
            Seed::AccountKey { index: 1 },
        ]
    );
    assert!(!bool::from(metas[0].is_signer));
    assert!(bool::from(metas[0].is_writable));
}

/// No transfer is happening. Mallory sends the hook instruction herself,
/// naming a real token account. The hook must refuse: only the Token
/// Extensions program, in the middle of a transfer, may run it. Otherwise
/// anyone could add to the count without moving a token.
#[test]
fn hook_refuses_a_call_outside_a_transfer() {
    let mut t = setup();
    let (meta_list, counter) = initialize(&mut t);

    // The token account exists but is not being transferred from.
    add_source_token(&mut t, OWNER, false);
    t.run(transfer_hook(meta_list, counter))
        .fails(TransferError::IsNotCurrentlyTransferring);

    assert_eq!(
        count(&t, &counter),
        0,
        "a direct call was counted as a transfer"
    );
}

// ---------------------------------------------------------------------------
// Transfers sent to the Token Extensions Program
// ---------------------------------------------------------------------------

const DECIMALS: u8 = 2;
/// What the sender holds of the token before any transfer.
const SENDER_TOKENS: u64 = 1_000;
const TRANSFER_AMOUNT: u64 = 40;
const WALLET_LAMPORTS: u64 = 10_000_000_000;
const LAMPORTS_FOR_RENT: u64 = 1_000_000_000;

/// Offsets of fields in the 165 base bytes of a token account.
const TOKEN_ACCOUNT_BASE_LENGTH: usize = 165;
const OWNER_START: usize = 32;
const AMOUNT_START: usize = 64;
const AMOUNT_END: usize = 72;
const STATE_OFFSET: usize = 108;
const STATE_INITIALIZED: u8 = 1;

/// Offsets of fields in the base bytes of a mint.
const MINT_AUTHORITY_START: usize = 4;
const SUPPLY_START: usize = 36;
const DECIMALS_OFFSET: usize = 44;
const IS_INITIALIZED_OFFSET: usize = 45;
/// The 4-byte tag of an optional field that is present.
const OPTION_SOME: [u8; 4] = 1u32.to_le_bytes();

/// What follows the base bytes of a Token Extensions Program account: a byte
/// that says whether it is a mint or a token account, then the extensions,
/// each a 2-byte type, a 2-byte length and its data.
const ACCOUNT_TYPE_MINT: u8 = 1;
const ACCOUNT_TYPE_TOKEN_ACCOUNT: u8 = 2;
/// `TransferHook`: type 14, 64 bytes of data.
const TRANSFER_HOOK_EXTENSION_HEADER: [u8; 4] = [14, 0, 64, 0];
/// `TransferHookAccount`: type 15, 1 byte of data.
const TRANSFER_HOOK_ACCOUNT_EXTENSION_HEADER: [u8; 4] = [15, 0, 1, 0];

/// Install `mint` as a Token Extensions Program mint whose transfer hook is
/// this program. The Token Extensions Program creates such a mint; the
/// program under test never does.
fn add_hook_mint(test: &mut Test, mint: Address) {
    // A mint with extensions is padded to the base length of a token account.
    let mut data = vec![0u8; TOKEN_ACCOUNT_BASE_LENGTH];
    data[..MINT_AUTHORITY_START].copy_from_slice(&OPTION_SOME);
    data[MINT_AUTHORITY_START..SUPPLY_START].copy_from_slice(PAYER.as_ref());
    data[SUPPLY_START..DECIMALS_OFFSET].copy_from_slice(&SENDER_TOKENS.to_le_bytes());
    data[DECIMALS_OFFSET] = DECIMALS;
    data[IS_INITIALIZED_OFFSET] = true as u8;
    data.push(ACCOUNT_TYPE_MINT);
    data.extend_from_slice(&TRANSFER_HOOK_EXTENSION_HEADER);
    // No address may change the hook program.
    data.extend_from_slice(&[0; 32]);
    data.extend_from_slice(ID.as_ref());
    test.set(mint, Token2022::ID, LAMPORTS_FOR_RENT, data);
}

/// The address of `wallet`'s token account for `mint`. Any address will do
/// for a token account, so derive one per wallet and mint.
fn token_account(wallet: Address, mint: Address) -> Address {
    Address::find_program_address(
        &[b"test-token-account", wallet.as_ref(), mint.as_ref()],
        &ID,
    )
    .0
}

/// Install `wallet`'s token account for `mint`, holding `amount`. No transfer
/// is running, so its `TransferHookAccount` flag is off.
fn add_token_account(test: &mut Test, wallet: Address, mint: Address, amount: u64) {
    let mut data = vec![0u8; TOKEN_ACCOUNT_BASE_LENGTH];
    data[..OWNER_START].copy_from_slice(mint.as_ref());
    data[OWNER_START..AMOUNT_START].copy_from_slice(wallet.as_ref());
    data[AMOUNT_START..AMOUNT_END].copy_from_slice(&amount.to_le_bytes());
    data[STATE_OFFSET] = STATE_INITIALIZED;
    data.push(ACCOUNT_TYPE_TOKEN_ACCOUNT);
    data.extend_from_slice(&TRANSFER_HOOK_ACCOUNT_EXTENSION_HEADER);
    data.push(false as u8);
    test.set(
        token_account(wallet, mint),
        Token2022::ID,
        LAMPORTS_FOR_RENT,
        data,
    );
}

fn tokens(test: &Test, wallet: Address, mint: Address) -> u64 {
    let amount = &test.data(&token_account(wallet, mint))[AMOUNT_START..AMOUNT_END];
    u64::from_le_bytes(amount.try_into().unwrap())
}

/// `AccountResolutionError::IncorrectAccount`: what the Token Extensions
/// Program returns when an account named in a transfer is not the account the
/// mint's ExtraAccountMetaList resolves to.
const INCORRECT_ACCOUNT: ProgramError = ProgramError::Custom(2_724_315_840);

/// `sender`'s instruction to the Token Extensions Program: send
/// `TRANSFER_AMOUNT` of `mint` to `recipient`. After the four accounts of
/// the transfer come `extra_accounts`, which are the accounts the mint's
/// ExtraAccountMetaList names, then the hook program and the list. The Token
/// Extensions Program works out from the list which accounts the hook needs,
/// and fails unless `extra_accounts` are those accounts.
fn transfer_checked(
    sender: Address,
    recipient: Address,
    mint: Address,
    extra_accounts: &[AccountMeta],
) -> Instruction {
    const TRANSFER_CHECKED: u8 = 12;
    let mut data = vec![TRANSFER_CHECKED];
    data.extend_from_slice(&TRANSFER_AMOUNT.to_le_bytes());
    data.push(DECIMALS);
    let mut accounts = vec![
        AccountMeta::new(token_account(sender, mint), false),
        AccountMeta::new_readonly(mint, false),
        AccountMeta::new(token_account(recipient, mint), false),
        AccountMeta::new_readonly(sender, true),
    ];
    accounts.extend_from_slice(extra_accounts);
    accounts.push(AccountMeta::new_readonly(ID, false));
    accounts.push(AccountMeta::new_readonly(
        Address::find_program_address(&[b"extra-account-metas", mint.as_ref()], &ID).0,
        false,
    ));
    Instruction::new_with_bytes(Token2022::ID, &data, accounts)
}

const BOB: Address = Address::new_from_array([7; 32]);
const ALICE: Address = Address::new_from_array([8; 32]);
const SECOND_MINT: Address = Address::new_from_array([6; 32]);

/// The program and the Token Extensions Program, with `mint` using this
/// program as its transfer hook, set up by the program's
/// `initialize_extra_account_meta_list`. Bob holds `SENDER_TOKENS` of it and
/// Alice none.
fn add_token_with_hook(test: &mut Test, mint: Address) {
    add_hook_mint(test, mint);
    add_token_account(test, BOB, mint, SENDER_TOKENS);
    add_token_account(test, ALICE, mint, 0);
    let instruction = initialize_instruction(test, mint);
    test.run(instruction).succeeds();
}

fn setup_for_transfers() -> Test {
    let mut test = Test::new(ID, "quasar_transfer_hook_counter");
    test.add_elf(Token2022::ID, mollusk_svm_programs_token::token2022::ELF);
    test.set(PAYER, SYSTEM, WALLET_LAMPORTS, vec![]);
    test.set(BOB, SYSTEM, WALLET_LAMPORTS, vec![]);
    add_token_with_hook(&mut test, MINT);
    test
}

/// Bob sends Alice tokens with the Token Extensions Program's
/// `TransferChecked`. It reads the mint's ExtraAccountMetaList, finds the
/// mint's counter and calls the hook with it. Each transfer adds one.
#[test]
fn a_transfer_adds_one_to_the_count() {
    let mut test = setup_for_transfers();
    let (_, counter) = pdas_for(MINT);
    let transfer = transfer_checked(BOB, ALICE, MINT, &[AccountMeta::new(counter, false)]);

    test.run(transfer.clone()).succeeds();
    assert_eq!(count(&test, &counter), 1);
    assert_eq!(tokens(&test, BOB, MINT), SENDER_TOKENS - TRANSFER_AMOUNT);
    assert_eq!(tokens(&test, ALICE, MINT), TRANSFER_AMOUNT);

    test.run(transfer).succeeds();
    assert_eq!(count(&test, &counter), 2);
    assert_eq!(tokens(&test, ALICE, MINT), 2 * TRANSFER_AMOUNT);
}

/// Bob names the counter of another token in his transfer. The Token
/// Extensions Program works out from the list that the hook needs this
/// mint's counter, and stops the transfer. No tokens move and neither count
/// changes.
#[test]
fn a_transfer_that_names_another_tokens_counter_fails() {
    let mut test = setup_for_transfers();
    add_token_with_hook(&mut test, SECOND_MINT);
    let (_, counter) = pdas_for(MINT);
    let (_, second_counter) = pdas_for(SECOND_MINT);

    let transfer = transfer_checked(BOB, ALICE, MINT, &[AccountMeta::new(second_counter, false)]);
    test.run(transfer).fails(INCORRECT_ACCOUNT);

    assert_eq!(count(&test, &counter), 0);
    assert_eq!(count(&test, &second_counter), 0);
    assert_eq!(tokens(&test, BOB, MINT), SENDER_TOKENS);
    assert_eq!(tokens(&test, ALICE, MINT), 0);
}
