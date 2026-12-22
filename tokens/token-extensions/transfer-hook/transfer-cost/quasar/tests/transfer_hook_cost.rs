use {
    quasar_lang::{
        Address, ProgramError,
        client::{AccountMeta, Instruction},
        wrapper::ProgramId,
    },
    quasar_spl::prelude::{Token, Token2022, token},
    quasar_test::Test,
    quasar_transfer_hook_cost::{
        ExecuteArgs, ID, TransferError, extra_account_metas::AssociatedTokenProgram, state::Counter,
    },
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
/// Bob sends the token and pays the fee. Alice receives the token.
const BOB: Address = Address::new_from_array([3; 32]);
const ALICE: Address = Address::new_from_array([4; 32]);
const SECOND_MINT: Address = Address::new_from_array([5; 32]);
const MALLORYS_HOOK_PROGRAM: Address = Address::new_from_array([6; 32]);
/// A Classic Token Program mint that is not wrapped SOL.
const OTHER_FEE_MINT: Address = Address::new_from_array([7; 32]);

/// Wrapped SOL, the token the fee is charged in.
const WSOL_MINT: Address = Address::from_str_const("So11111111111111111111111111111111111111112");
const WSOL_DECIMALS: u8 = 9;

const DECIMALS: u8 = 2;
/// What Bob holds of the token before any transfer.
const BOB_TOKENS: u64 = 1_000;
/// What Bob holds of wrapped SOL, and how much of it he has approved the
/// delegate PDA to spend.
const BOB_WSOL: u64 = 5_000_000;
const BOB_FEE_ALLOWANCE: u64 = 300;

/// The Classic Token Program's `TokenError::InsufficientFunds`, which it
/// also returns when a delegate tries to move more than it was approved for.
const TOKEN_INSUFFICIENT_FUNDS: ProgramError = ProgramError::Custom(1);
/// The Classic Token Program's `TokenError::OwnerMismatch`: the signer of a
/// transfer is neither the owner of the source nor its approved delegate.
const TOKEN_OWNER_MISMATCH: ProgramError = ProgramError::Custom(4);

/// Offsets of fields in the 165 base bytes of a token account, which both
/// token programs share.
const TOKEN_ACCOUNT_BASE_LENGTH: usize = 165;
const OWNER_START: usize = 32;
const AMOUNT_START: usize = 64;
const DELEGATE_OPTION_START: usize = 72;
const DELEGATE_START: usize = 76;
const STATE_OFFSET: usize = 108;
const DELEGATED_AMOUNT_START: usize = 121;
const STATE_INITIALIZED: u8 = 1;
/// The 4-byte tag of an optional field that is present.
const OPTION_SOME: [u8; 4] = 1u32.to_le_bytes();

/// Offsets of fields in the 82 bytes of a mint.
const MINT_LENGTH: usize = 82;
const MINT_AUTHORITY_START: usize = 4;
const SUPPLY_START: usize = 36;
const DECIMALS_OFFSET: usize = 44;
const IS_INITIALIZED_OFFSET: usize = 45;

/// What follows the base bytes of a Token Extensions Program account: a byte
/// that says whether it is a mint or a token account, then the extensions,
/// each a 2-byte type, a 2-byte length and its data.
const ACCOUNT_TYPE_MINT: u8 = 1;
const ACCOUNT_TYPE_TOKEN_ACCOUNT: u8 = 2;
/// `TransferHook`: type 14, 64 bytes of data.
const TRANSFER_HOOK_EXTENSION_HEADER: [u8; 4] = [14, 0, 64, 0];
/// `TransferHookAccount`: type 15, 1 byte of data.
const TRANSFER_HOOK_ACCOUNT_EXTENSION_HEADER: [u8; 4] = [15, 0, 1, 0];

/// Index of the counter in the hook call, after the 5 accounts every hook is
/// passed and the 6 entries of the list that come before it.
const COUNTER_ACCOUNT_INDEX: usize = 11;

const LAMPORTS_FOR_RENT: u64 = 1_000_000_000;
const WALLET_LAMPORTS: u64 = 10_000_000_000;

fn pda(seeds: &[&[u8]]) -> Address {
    Address::find_program_address(seeds, &ID).0
}

fn meta_list(mint: Address) -> Address {
    pda(&[b"extra-account-metas", mint.as_ref()])
}

fn counter(mint: Address) -> Address {
    pda(&[b"counter", mint.as_ref()])
}

fn delegate() -> Address {
    pda(&[b"delegate"])
}

/// A wallet's token account for `mint`. Any address will do for a Token
/// Extensions Program token account, so derive one per wallet and mint.
fn token_account(wallet: Address, mint: Address) -> Address {
    pda(&[b"test-token-account", wallet.as_ref(), mint.as_ref()])
}

/// A wallet's token account for the fee token `fee_mint`: its associated
/// token account, which is where the ExtraAccountMetaList points for wrapped
/// SOL.
fn fee_token_account(wallet: Address, fee_mint: Address) -> Address {
    let seeds: &[&[u8]] = &[wallet.as_ref(), Token::ID.as_ref(), fee_mint.as_ref()];
    Address::find_program_address(seeds, &AssociatedTokenProgram::ID).0
}

/// The program, with both token programs and the associated token program
/// loaded.
fn new_test() -> Test {
    let mut test = Test::new(ID, "quasar_transfer_hook_cost");
    test.add_elf(Token2022::ID, mollusk_svm_programs_token::token2022::ELF);
    test.add_elf(Token::ID, Test::spl_token_elf());
    test.add_elf(
        AssociatedTokenProgram::ID,
        mollusk_svm_programs_token::associated_token::ELF,
    );
    test
}

/// Adds `key` as an empty system account unless the test already has it:
/// every account an instruction names must exist.
fn touch(test: &mut Test, key: Address) {
    if !test.state().iter().any(|(known, ..)| *known == key) {
        test.set(key, SYSTEM, 0, vec![]);
    }
}

/// Install a Token Extensions Program mint whose transfer hook is
/// `hook_program`. The Token Extensions Program creates such a mint; the
/// program under test never does.
fn add_mint(test: &mut Test, mint: Address, hook_program: Address) {
    // A mint with extensions is padded to the base length of a token account.
    let mut data = vec![0u8; TOKEN_ACCOUNT_BASE_LENGTH];
    data[..MINT_AUTHORITY_START].copy_from_slice(&OPTION_SOME);
    data[MINT_AUTHORITY_START..SUPPLY_START].copy_from_slice(PAYER.as_ref());
    data[SUPPLY_START..DECIMALS_OFFSET].copy_from_slice(&BOB_TOKENS.to_le_bytes());
    data[DECIMALS_OFFSET] = DECIMALS;
    data[IS_INITIALIZED_OFFSET] = true as u8;
    data.push(ACCOUNT_TYPE_MINT);
    data.extend_from_slice(&TRANSFER_HOOK_EXTENSION_HEADER);
    // No address may change the hook program.
    data.extend_from_slice(&[0; 32]);
    data.extend_from_slice(hook_program.as_ref());
    test.set(mint, Token2022::ID, LAMPORTS_FOR_RENT, data);
}

/// Install a Classic Token Program mint, the fee token, whose mint authority
/// is `PAYER`.
fn add_fee_mint(test: &mut Test, fee_mint: Address) {
    let mut data = vec![0u8; MINT_LENGTH];
    data[..MINT_AUTHORITY_START].copy_from_slice(&OPTION_SOME);
    data[MINT_AUTHORITY_START..SUPPLY_START].copy_from_slice(PAYER.as_ref());
    data[DECIMALS_OFFSET] = WSOL_DECIMALS;
    data[IS_INITIALIZED_OFFSET] = true as u8;
    test.set(fee_mint, Token::ID, LAMPORTS_FOR_RENT, data);
}

/// Install `wallet`'s Token Extensions Program token account for `mint`.
/// `is_transferring` is the flag the Token Extensions Program sets on the
/// source and destination for the length of its call into the hook.
fn add_token_account(
    test: &mut Test,
    wallet: Address,
    mint: Address,
    amount: u64,
    is_transferring: bool,
) {
    let mut data = vec![0u8; TOKEN_ACCOUNT_BASE_LENGTH];
    data[..OWNER_START].copy_from_slice(mint.as_ref());
    data[OWNER_START..AMOUNT_START].copy_from_slice(wallet.as_ref());
    data[AMOUNT_START..DELEGATE_OPTION_START].copy_from_slice(&amount.to_le_bytes());
    data[STATE_OFFSET] = STATE_INITIALIZED;
    data.push(ACCOUNT_TYPE_TOKEN_ACCOUNT);
    data.extend_from_slice(&TRANSFER_HOOK_ACCOUNT_EXTENSION_HEADER);
    data.push(is_transferring as u8);
    test.set(
        token_account(wallet, mint),
        Token2022::ID,
        LAMPORTS_FOR_RENT,
        data,
    );
}

/// Install `wallet`'s token account for the fee token, holding `amount`,
/// with the delegate PDA approved to spend `allowance` of it.
fn add_fee_token_account(
    test: &mut Test,
    wallet: Address,
    fee_mint: Address,
    amount: u64,
    allowance: u64,
) {
    let mut data = vec![0u8; TOKEN_ACCOUNT_BASE_LENGTH];
    data[..OWNER_START].copy_from_slice(fee_mint.as_ref());
    data[OWNER_START..AMOUNT_START].copy_from_slice(wallet.as_ref());
    data[AMOUNT_START..DELEGATE_OPTION_START].copy_from_slice(&amount.to_le_bytes());
    if allowance > 0 {
        data[DELEGATE_OPTION_START..DELEGATE_START].copy_from_slice(&OPTION_SOME);
        data[DELEGATE_START..STATE_OFFSET].copy_from_slice(delegate().as_ref());
        data[DELEGATED_AMOUNT_START..DELEGATED_AMOUNT_START + 8]
            .copy_from_slice(&allowance.to_le_bytes());
    }
    data[STATE_OFFSET] = STATE_INITIALIZED;
    test.set(
        fee_token_account(wallet, fee_mint),
        Token::ID,
        LAMPORTS_FOR_RENT,
        data,
    );
}

/// Install the fee token `fee_mint`, Bob's account of it holding `BOB_WSOL`
/// with the delegate PDA approved for `bob_allowance`, and the delegate's
/// account of it, which collects the fees.
fn add_fee_token(test: &mut Test, fee_mint: Address, bob_allowance: u64) {
    add_fee_mint(test, fee_mint);
    add_fee_token_account(test, BOB, fee_mint, BOB_WSOL, bob_allowance);
    add_fee_token_account(test, delegate(), fee_mint, 0, 0);
}

/// The program's `initialize_extra_account_meta_list` for `mint`, with the
/// accounts it creates added to the test as empty system accounts.
fn initialize(test: &mut Test, mint: Address) -> Instruction {
    touch(test, meta_list(mint));
    touch(test, counter(mint));
    quasar_transfer_hook_cost::initialize_extra_account_meta_list::instruction(
        (PAYER, meta_list(mint), mint, counter(mint), SYSTEM),
        (),
    )
}

/// Everything a transfer of `MINT` from Bob to Alice needs: the mint, with
/// `hook_program` as its transfer hook; a token account each; wrapped SOL
/// accounts, with the delegate PDA approved for `bob_allowance` of Bob's;
/// and the mint's ExtraAccountMetaList and counter, which the program's
/// `initialize_extra_account_meta_list` creates.
///
/// `is_transferring` puts both token accounts in the state they are in while
/// the Token Extensions Program is calling the hook.
fn setup(hook_program: Option<Address>, bob_allowance: u64, is_transferring: bool) -> Test {
    let mut test = new_test();
    test.set(PAYER, SYSTEM, WALLET_LAMPORTS, vec![]);
    test.set(BOB, SYSTEM, WALLET_LAMPORTS, vec![]);
    add_mint(&mut test, MINT, hook_program.unwrap_or(ID));
    add_token_account(&mut test, BOB, MINT, BOB_TOKENS, is_transferring);
    add_token_account(&mut test, ALICE, MINT, 0, is_transferring);
    add_fee_token(&mut test, WSOL_MINT, bob_allowance);
    // The delegate holds nothing, but the hook call names it.
    touch(&mut test, delegate());
    let instruction = initialize(&mut test, MINT);
    test.run(instruction).succeeds();
    test
}

/// The call the Token Extensions Program makes into the hook when `owner`
/// sends `amount` of `MINT` to Alice from Bob's token account, paying the fee
/// from `sender_wsol_token_account`.
fn hook_call_from(
    fee_mint: Address,
    amount: u64,
    owner: Address,
    sender_wsol_token_account: Address,
) -> Instruction {
    let accounts = (
        token_account(BOB, MINT),
        MINT,
        token_account(ALICE, MINT),
        owner,
        meta_list(MINT),
        fee_mint,
        Token::ID,
        AssociatedTokenProgram::ID,
        delegate(),
        fee_token_account(delegate(), fee_mint),
        sender_wsol_token_account,
        counter(MINT),
    );
    quasar_transfer_hook_cost::transfer_hook::instruction(accounts, ExecuteArgs { amount })
}

/// The call the Token Extensions Program makes into the hook when Bob sends
/// `amount` of `MINT` to Alice, paying the fee in `fee_mint`.
fn hook_call(fee_mint: Address, amount: u64) -> Instruction {
    hook_call_from(fee_mint, amount, BOB, fee_token_account(BOB, fee_mint))
}

/// Bob's instruction to the Token Extensions Program: send `amount` of
/// `MINT` to Alice. After the four accounts of the transfer come the
/// accounts the mint's ExtraAccountMetaList names, the hook program and the
/// list. The Token Extensions Program works out from the list which accounts
/// the hook needs, and fails if any is missing.
fn transfer(amount: u64) -> Instruction {
    const TRANSFER_CHECKED: u8 = 12;
    let mut data = vec![TRANSFER_CHECKED];
    data.extend_from_slice(&amount.to_le_bytes());
    data.push(DECIMALS);
    let delegate = delegate();
    Instruction::new_with_bytes(
        Token2022::ID,
        &data,
        vec![
            AccountMeta::new(token_account(BOB, MINT), false),
            AccountMeta::new_readonly(MINT, false),
            AccountMeta::new(token_account(ALICE, MINT), false),
            AccountMeta::new_readonly(BOB, true),
            AccountMeta::new_readonly(WSOL_MINT, false),
            AccountMeta::new_readonly(Token::ID, false),
            AccountMeta::new_readonly(AssociatedTokenProgram::ID, false),
            AccountMeta::new(delegate, false),
            AccountMeta::new(fee_token_account(delegate, WSOL_MINT), false),
            AccountMeta::new(fee_token_account(BOB, WSOL_MINT), false),
            AccountMeta::new(counter(MINT), false),
            AccountMeta::new_readonly(ID, false),
            AccountMeta::new_readonly(meta_list(MINT), false),
        ],
    )
}

/// The amount a token account of either token program holds.
fn tokens(test: &Test, address: Address) -> u64 {
    let amount = &test.data(&address)[AMOUNT_START..DELEGATE_OPTION_START];
    u64::from_le_bytes(amount.try_into().unwrap())
}

fn bob_wsol(test: &Test) -> u64 {
    tokens(test, fee_token_account(BOB, WSOL_MINT))
}

fn delegate_wsol(test: &Test) -> u64 {
    tokens(test, fee_token_account(delegate(), WSOL_MINT))
}

fn count(test: &Test, mint: Address) -> u64 {
    test.read::<Counter>(&counter(mint)).count
}

/// The instruction the Token Extensions Program sends a transfer hook. Its
/// discriminator is the type of the list's entry in the account.
struct Execute;

impl SplDiscriminate for Execute {
    const SPL_DISCRIMINATOR: ArrayDiscriminator =
        ArrayDiscriminator::new([105, 37, 101, 197, 75, 251, 102, 26]);
}

/// Read an ExtraAccountMetaList account with `spl-tlv-account-resolution`,
/// the crate the Token Extensions Program reads it with during a transfer.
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

/// The list must decode to the seven accounts the Anchor versions of this
/// program store, in the same order.
#[test]
fn extra_account_meta_list_decodes_to_the_accounts_the_hook_needs() {
    let test = setup(None, BOB_FEE_ALLOWANCE, false);

    let metas = decode_extra_account_metas(test.data(&meta_list(MINT)));
    assert_eq!(metas.len(), 7);

    // Accounts 5 to 7 are fixed addresses (kind 0), and the hook writes to
    // none of them.
    let fixed_addresses = [WSOL_MINT, Token::ID, AssociatedTokenProgram::ID];
    for (meta, address) in metas.iter().zip(fixed_addresses) {
        assert_eq!(meta.discriminator, 0);
        assert_eq!(meta.address_config, address.to_bytes());
        assert!(!bool::from(meta.is_signer));
        assert!(!bool::from(meta.is_writable));
    }

    // The rest are found from seeds, and the hook writes to each. An account
    // seed is the address of the account at that index of the hook call.
    let literal = |bytes: &[u8]| Seed::Literal {
        bytes: bytes.to_vec(),
    };
    let account = |index| Seed::AccountKey { index };
    let pda_of_hook_program =
        |seeds: &[Seed]| ExtraAccountMeta::new_with_seeds(seeds, false, true).unwrap();
    // The associated token program is account 7 of the hook call.
    let associated_token_account = |seeds: &[Seed]| {
        ExtraAccountMeta::new_external_pda_with_seeds(7, seeds, false, true).unwrap()
    };
    let expected = [
        // 8: the delegate
        pda_of_hook_program(&[literal(b"delegate")]),
        // 9: the delegate's wrapped SOL token account. Its seeds are the
        // delegate (8), the Classic Token Program (6) and the wrapped SOL
        // mint (5).
        associated_token_account(&[account(8), account(6), account(5)]),
        // 10: the wrapped SOL token account of the owner (3), who pays
        associated_token_account(&[account(3), account(6), account(5)]),
        // 11: the counter of the mint (1)
        pda_of_hook_program(&[literal(b"counter"), account(1)]),
    ];
    assert_eq!(&metas[3..], &expected);
}

/// Bob sends Alice 40 of the token with an ordinary instruction to the Token
/// Extensions Program. That program reads the mint's ExtraAccountMetaList,
/// finds the hook's accounts from it and calls `transfer_hook`, which takes
/// the fee from Bob's wrapped SOL and counts the transfer.
#[test]
fn a_transfer_charges_the_sender_in_wrapped_sol() {
    let mut test = setup(None, BOB_FEE_ALLOWANCE, false);

    test.run(transfer(40)).succeeds();

    assert_eq!(tokens(&test, token_account(BOB, MINT)), BOB_TOKENS - 40);
    assert_eq!(tokens(&test, token_account(ALICE, MINT)), 40);
    // The fee is one lamport of wrapped SOL for each minor unit transferred.
    assert_eq!(bob_wsol(&test), BOB_WSOL - 40);
    assert_eq!(delegate_wsol(&test), 40);
    assert_eq!(count(&test, MINT), 1);
}

/// The fee of a transfer may use up everything Bob approved the delegate PDA
/// to spend, and no more than that.
#[test]
fn a_transfer_fails_when_its_fee_is_more_than_the_sender_approved() {
    let mut test = setup(None, BOB_FEE_ALLOWANCE, false);

    test.run(transfer(BOB_FEE_ALLOWANCE + 1))
        .fails(TOKEN_INSUFFICIENT_FUNDS);
    assert_eq!(tokens(&test, token_account(BOB, MINT)), BOB_TOKENS);
    assert_eq!(bob_wsol(&test), BOB_WSOL);
    assert_eq!(count(&test, MINT), 0);

    test.run(transfer(BOB_FEE_ALLOWANCE)).succeeds();
    assert_eq!(tokens(&test, token_account(ALICE, MINT)), BOB_FEE_ALLOWANCE);
    assert_eq!(delegate_wsol(&test), BOB_FEE_ALLOWANCE);
}

/// Bob has not approved the delegate PDA to spend his wrapped SOL, so the
/// hook cannot collect the fee, and the transfer of the token fails with it.
#[test]
fn a_transfer_fails_when_the_sender_has_not_approved_the_delegate() {
    let mut test = setup(None, 0, false);

    test.run(transfer(40)).fails(TOKEN_OWNER_MISMATCH);

    assert_eq!(tokens(&test, token_account(BOB, MINT)), BOB_TOKENS);
    assert_eq!(bob_wsol(&test), BOB_WSOL);
    assert_eq!(count(&test, MINT), 0);
}

/// The count is a `u64`, so it passes 255, the most a one-byte count could
/// hold, and the token can still be transferred.
#[test]
fn a_token_can_be_transferred_more_than_255_times() {
    let mut test = setup(None, BOB_FEE_ALLOWANCE, false);

    for _ in 0..256 {
        test.run(transfer(1)).succeeds();
    }

    assert_eq!(count(&test, MINT), 256);
    assert_eq!(delegate_wsol(&test), 256);
}

/// Each mint has its own counter, so a transfer of one token does not change
/// the count of another.
#[test]
fn each_token_has_its_own_counter() {
    let mut test = setup(None, BOB_FEE_ALLOWANCE, false);
    add_mint(&mut test, SECOND_MINT, ID);
    let instruction = initialize(&mut test, SECOND_MINT);
    test.run(instruction).succeeds();

    test.run(transfer(40)).succeeds();

    assert_eq!(count(&test, MINT), 1);
    assert_eq!(count(&test, SECOND_MINT), 0);
}

/// No transfer is happening. Mallory sends the hook instruction herself,
/// naming Bob's accounts. The hook refuses: only the Token Extensions
/// Program, in the middle of a transfer, may run it. Otherwise anyone could
/// make Bob pay the fee without a token moving.
#[test]
fn hook_refuses_a_call_outside_a_transfer() {
    let mut test = setup(None, BOB_FEE_ALLOWANCE, false);

    test.run(hook_call(WSOL_MINT, BOB_FEE_ALLOWANCE))
        .fails(TransferError::IsNotCurrentlyTransferring);

    assert_eq!(bob_wsol(&test), BOB_WSOL);
    assert_eq!(count(&test, MINT), 0);
}

/// Mallory creates her own token, with her own program as its transfer hook,
/// and opens an account for it in Bob's name. When she sends that token to
/// Bob's account, the Token Extensions Program marks both accounts as
/// transferring and calls her program, which calls this hook claiming Bob is
/// paying to transfer `BOB_FEE_ALLOWANCE` tokens. Bob signed nothing. The
/// hook refuses, because the token being transferred does not use this hook.
#[test]
fn hook_refuses_a_mint_that_uses_another_hook_program() {
    let mut test = setup(Some(MALLORYS_HOOK_PROGRAM), BOB_FEE_ALLOWANCE, true);

    test.run(hook_call(WSOL_MINT, BOB_FEE_ALLOWANCE))
        .fails(TransferError::MintDoesNotUseThisHook);

    assert_eq!(bob_wsol(&test), BOB_WSOL);
}

/// The same call for a mint that does use this hook is the call the Token
/// Extensions Program makes during a transfer, and it charges the fee.
#[test]
fn hook_charges_the_sender_of_a_mint_that_uses_this_hook() {
    let mut test = setup(None, BOB_FEE_ALLOWANCE, true);

    test.run(hook_call(WSOL_MINT, BOB_FEE_ALLOWANCE)).succeeds();

    assert_eq!(bob_wsol(&test), BOB_WSOL - BOB_FEE_ALLOWANCE);
    assert_eq!(delegate_wsol(&test), BOB_FEE_ALLOWANCE);
    assert_eq!(count(&test, MINT), 1);
}

/// While Bob's transfer is running, the hook is called with Alice named as
/// the owner who pays. Alice has approved the delegate PDA too, but the
/// source token account is Bob's, so the hook refuses to charge her.
#[test]
fn hook_refuses_an_owner_who_does_not_own_the_source_token_account() {
    const ALICE_WSOL: u64 = 2_000_000;
    let mut test = setup(None, BOB_FEE_ALLOWANCE, true);
    test.set(ALICE, SYSTEM, WALLET_LAMPORTS, vec![]);
    add_fee_token_account(&mut test, ALICE, WSOL_MINT, ALICE_WSOL, BOB_FEE_ALLOWANCE);

    // The `token(authority = owner)` constraint on the source token account
    // refuses it.
    test.run(hook_call_from(
        WSOL_MINT,
        BOB_FEE_ALLOWANCE,
        ALICE,
        fee_token_account(ALICE, WSOL_MINT),
    ))
    .fails(token::Error::Authority);

    assert_eq!(
        tokens(&test, fee_token_account(ALICE, WSOL_MINT)),
        ALICE_WSOL
    );
    assert_eq!(count(&test, MINT), 0);
}

/// The hook charges in wrapped SOL and refuses any other fee token, even
/// one Bob has approved the delegate PDA to spend.
#[test]
fn hook_refuses_a_fee_token_that_is_not_wrapped_sol() {
    let mut test = setup(None, BOB_FEE_ALLOWANCE, true);
    add_fee_token(&mut test, OTHER_FEE_MINT, BOB_FEE_ALLOWANCE);

    test.run(hook_call(OTHER_FEE_MINT, BOB_FEE_ALLOWANCE))
        .fails(TransferError::FeeTokenIsNotWrappedSol);

    assert_eq!(
        tokens(&test, fee_token_account(BOB, OTHER_FEE_MINT)),
        BOB_WSOL
    );
}

/// The hook adds to the counter it is passed, so it refuses any account in
/// the counter's place that is not the counter of the mint being
/// transferred. Here that account is the counter of another mint.
#[test]
fn hook_refuses_the_counter_of_another_mint() {
    let mut test = setup(None, BOB_FEE_ALLOWANCE, true);
    add_mint(&mut test, SECOND_MINT, ID);
    let instruction = initialize(&mut test, SECOND_MINT);
    test.run(instruction).succeeds();

    let mut instruction = hook_call(WSOL_MINT, 1);
    instruction.accounts[COUNTER_ACCOUNT_INDEX].pubkey = counter(SECOND_MINT);
    test.run(instruction).fails(ProgramError::InvalidSeeds);

    assert_eq!(count(&test, SECOND_MINT), 0);
    assert_eq!(bob_wsol(&test), BOB_WSOL);
}

/// `initialize_extra_account_meta_list` refuses an address that holds no
/// mint, and creates neither account for it.
#[test]
fn initialize_refuses_an_account_that_is_not_a_mint() {
    let mut test = new_test();
    test.set(PAYER, SYSTEM, WALLET_LAMPORTS, vec![]);
    test.set(BOB, SYSTEM, WALLET_LAMPORTS, vec![]);

    let instruction = initialize(&mut test, BOB);
    test.run(instruction).fails(ProgramError::IllegalOwner);

    // Both addresses are still empty system accounts.
    for address in [meta_list(BOB), counter(BOB)] {
        assert_eq!(test.owner(&address), SYSTEM);
        assert_eq!(test.lamports(&address), 0);
        assert!(test.data(&address).is_empty());
    }
}
