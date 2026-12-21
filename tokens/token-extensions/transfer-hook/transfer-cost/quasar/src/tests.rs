use {
    crate::{
        cpi::{InitializeExtraAccountMetaListInstruction, TransferHookInstruction},
        errors::TransferError,
        state::{Counter, DelegatePda, ExtraAccountMetaListPda},
    },
    quasar_lang::prelude::QuasarError,
    quasar_test::prelude::*,
    spl_discriminator::{ArrayDiscriminator, SplDiscriminate},
    spl_tlv_account_resolution::{
        account::ExtraAccountMeta, seeds::Seed, state::ExtraAccountMetaList,
    },
    spl_type_length_value::state::TlvStateBorrowed,
};

// Deterministic addresses keep tests independent of discovery order.
const PAYER: Pubkey = Pubkey::new_from_array([1; 32]);
const MINT: Pubkey = Pubkey::new_from_array([2; 32]);
/// Bob sends the token and pays the fee. Alice receives the token.
const BOB: Pubkey = Pubkey::new_from_array([3; 32]);
const ALICE: Pubkey = Pubkey::new_from_array([4; 32]);
const SECOND_MINT: Pubkey = Pubkey::new_from_array([5; 32]);
const MALLORYS_HOOK_PROGRAM: Pubkey = Pubkey::new_from_array([6; 32]);
/// A Classic Token Program mint that is not wrapped SOL.
const OTHER_FEE_MINT: Pubkey = Pubkey::new_from_array([7; 32]);

/// Wrapped SOL, the token the fee is charged in.
const WSOL_MINT: Pubkey = Pubkey::from_str_const("So11111111111111111111111111111111111111112");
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

fn meta_list(test: &Test, mint: Pubkey) -> Pubkey {
    test.derive_pda(ExtraAccountMetaListPda::seeds(&mint))
}

fn counter(test: &Test, mint: Pubkey) -> Pubkey {
    test.derive_pda(Counter::seeds(&mint))
}

fn delegate(test: &Test) -> Pubkey {
    test.derive_pda(DelegatePda::seeds())
}

/// A wallet's token account for `mint`. Any address will do for a Token
/// Extensions Program token account, so derive one per wallet and mint.
fn token_account(test: &Test, wallet: Pubkey, mint: Pubkey) -> Pubkey {
    let seeds: &[&[u8]] = &[b"test-token-account", wallet.as_ref(), mint.as_ref()];
    Pubkey::find_program_address(seeds, &test.program_id()).0
}

/// A wallet's token account for the fee token `fee_mint`: its associated
/// token account, which is where the ExtraAccountMetaList points for wrapped
/// SOL.
fn fee_token_account(test: &Test, wallet: Pubkey, fee_mint: Pubkey) -> Pubkey {
    test.derive_ata(wallet, fee_mint, TokenProgram::Legacy)
}

/// Install a Token Extensions Program mint whose transfer hook is
/// `hook_program`. The Token Extensions Program creates such a mint; the
/// program under test never does.
fn add_mint(test: &mut Test, mint: Pubkey, hook_program: Pubkey) {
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
    test.set_account(Account::new(
        mint,
        SPL_TOKEN_2022_PROGRAM_ID,
        LAMPORTS_FOR_RENT,
        data,
    ));
}

/// Install `wallet`'s Token Extensions Program token account for `mint`.
/// `is_transferring` is the flag the Token Extensions Program sets on the
/// source and destination for the length of its call into the hook.
fn add_token_account(
    test: &mut Test,
    wallet: Pubkey,
    mint: Pubkey,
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
    test.set_account(Account::new(
        token_account(test, wallet, mint),
        SPL_TOKEN_2022_PROGRAM_ID,
        LAMPORTS_FOR_RENT,
        data,
    ));
}

/// Install `wallet`'s token account for the fee token, holding `amount`,
/// with the delegate PDA approved to spend `allowance` of it.
fn add_fee_token_account(
    test: &mut Test,
    wallet: Pubkey,
    fee_mint: Pubkey,
    amount: u64,
    allowance: u64,
) {
    let mut data = vec![0u8; TOKEN_ACCOUNT_BASE_LENGTH];
    data[..OWNER_START].copy_from_slice(fee_mint.as_ref());
    data[OWNER_START..AMOUNT_START].copy_from_slice(wallet.as_ref());
    data[AMOUNT_START..DELEGATE_OPTION_START].copy_from_slice(&amount.to_le_bytes());
    if allowance > 0 {
        data[DELEGATE_OPTION_START..DELEGATE_START].copy_from_slice(&OPTION_SOME);
        data[DELEGATE_START..STATE_OFFSET].copy_from_slice(delegate(test).as_ref());
        data[DELEGATED_AMOUNT_START..DELEGATED_AMOUNT_START + 8]
            .copy_from_slice(&allowance.to_le_bytes());
    }
    data[STATE_OFFSET] = STATE_INITIALIZED;
    test.set_account(Account::new(
        fee_token_account(test, wallet, fee_mint),
        SPL_TOKEN_PROGRAM_ID,
        LAMPORTS_FOR_RENT,
        data,
    ));
}

/// Install the fee token `fee_mint`, Bob's account of it holding `BOB_WSOL`
/// with the delegate PDA approved for `bob_allowance`, and the delegate's
/// account of it, which collects the fees.
fn add_fee_token(test: &mut Test, fee_mint: Pubkey, bob_allowance: u64) {
    test.add(Mint::new(PAYER).at(fee_mint).decimals(WSOL_DECIMALS));
    add_fee_token_account(test, BOB, fee_mint, BOB_WSOL, bob_allowance);
    let delegate = delegate(test);
    add_fee_token_account(test, delegate, fee_mint, 0, 0);
}

/// Everything a transfer of `mint` from Bob to Alice needs: the mint, with
/// `hook_program` as its transfer hook; a token account each; wrapped SOL
/// accounts, with the delegate PDA approved for `bob_allowance` of Bob's;
/// and the mint's ExtraAccountMetaList and counter, which the program's
/// `initialize_extra_account_meta_list` creates.
///
/// `is_transferring` puts both token accounts in the state they are in while
/// the Token Extensions Program is calling the hook.
fn setup(
    test: &mut Test,
    mint: Pubkey,
    hook_program: Pubkey,
    bob_allowance: u64,
    is_transferring: bool,
) {
    test.add(Wallet::new().at(PAYER));
    test.add(Wallet::new().at(BOB));
    add_mint(test, mint, hook_program);
    add_token_account(test, BOB, mint, BOB_TOKENS, is_transferring);
    add_token_account(test, ALICE, mint, 0, is_transferring);
    add_fee_token(test, WSOL_MINT, bob_allowance);
    test.send(InitializeExtraAccountMetaListInstruction { payer: PAYER, mint })
        .succeeds();
}

/// The call the Token Extensions Program makes into the hook when Bob sends
/// `amount` of `mint` to Alice. The instruction derives the list, the
/// delegate and the counter from their seeds.
fn hook_call(test: &Test, mint: Pubkey, fee_mint: Pubkey, amount: u64) -> TransferHookInstruction {
    TransferHookInstruction {
        source_token: token_account(test, BOB, mint),
        mint,
        destination_token: token_account(test, ALICE, mint),
        owner: BOB,
        wsol_mint: fee_mint,
        delegate_wsol_token_account: fee_token_account(test, delegate(test), fee_mint),
        sender_wsol_token_account: fee_token_account(test, BOB, fee_mint),
        amount,
    }
}

/// Bob's instruction to the Token Extensions Program: send `amount` of
/// `MINT` to Alice. After the four accounts of the transfer come the
/// accounts the mint's ExtraAccountMetaList names, the hook program and the
/// list. The Token Extensions Program works out from the list which accounts
/// the hook needs, and fails if any is missing.
fn transfer(test: &Test, amount: u64) -> Instruction {
    const TRANSFER_CHECKED: u8 = 12;
    let mut data = vec![TRANSFER_CHECKED];
    data.extend_from_slice(&amount.to_le_bytes());
    data.push(DECIMALS);
    let delegate = delegate(test);
    Instruction {
        program_id: SPL_TOKEN_2022_PROGRAM_ID,
        accounts: vec![
            AccountMeta::new(token_account(test, BOB, MINT), false),
            AccountMeta::new_readonly(MINT, false),
            AccountMeta::new(token_account(test, ALICE, MINT), false),
            AccountMeta::new_readonly(BOB, true),
            AccountMeta::new_readonly(WSOL_MINT, false),
            AccountMeta::new_readonly(SPL_TOKEN_PROGRAM_ID, false),
            AccountMeta::new_readonly(SPL_ASSOCIATED_TOKEN_PROGRAM_ID, false),
            AccountMeta::new(delegate, false),
            AccountMeta::new(fee_token_account(test, delegate, WSOL_MINT), false),
            AccountMeta::new(fee_token_account(test, BOB, WSOL_MINT), false),
            AccountMeta::new(counter(test, MINT), false),
            AccountMeta::new_readonly(test.program_id(), false),
            AccountMeta::new_readonly(meta_list(test, MINT), false),
        ],
        data,
    }
}

/// The amount a token account of either token program holds.
/// `Test::tokens` cannot read a token account that has extensions.
fn tokens(test: &Test, address: Pubkey) -> u64 {
    let data = test.account(address).expect("token account missing").data;
    let amount = &data[AMOUNT_START..DELEGATE_OPTION_START];
    u64::from_le_bytes(amount.try_into().unwrap())
}

fn bob_wsol(test: &Test) -> u64 {
    tokens(test, fee_token_account(test, BOB, WSOL_MINT))
}

fn delegate_wsol(test: &Test) -> u64 {
    tokens(test, fee_token_account(test, delegate(test), WSOL_MINT))
}

fn count(test: &Test, mint: Pubkey) -> u64 {
    u64::from(test.read::<Counter>(counter(test, mint)).count)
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
#[quasar_test]
fn extra_account_meta_list_decodes_to_the_accounts_the_hook_needs(test: &mut Test) {
    setup(test, MINT, test.program_id(), BOB_FEE_ALLOWANCE, false);

    let metas = decode_extra_account_metas(&test.account(meta_list(test, MINT)).unwrap().data);
    assert_eq!(metas.len(), 7);

    // Accounts 5 to 7 are fixed addresses (kind 0), and the hook writes to
    // none of them.
    let fixed_addresses = [
        WSOL_MINT,
        SPL_TOKEN_PROGRAM_ID,
        SPL_ASSOCIATED_TOKEN_PROGRAM_ID,
    ];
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
#[quasar_test]
fn a_transfer_charges_the_sender_in_wrapped_sol(test: &mut Test) {
    setup(test, MINT, test.program_id(), BOB_FEE_ALLOWANCE, false);

    test.send(transfer(test, 40)).succeeds();

    assert_eq!(
        tokens(test, token_account(test, BOB, MINT)),
        BOB_TOKENS - 40
    );
    assert_eq!(tokens(test, token_account(test, ALICE, MINT)), 40);
    // The fee is one lamport of wrapped SOL for each minor unit transferred.
    assert_eq!(bob_wsol(test), BOB_WSOL - 40);
    assert_eq!(delegate_wsol(test), 40);
    assert_eq!(count(test, MINT), 1);
}

/// The fee of a transfer may use up everything Bob approved the delegate PDA
/// to spend, and no more than that.
#[quasar_test]
fn a_transfer_fails_when_its_fee_is_more_than_the_sender_approved(test: &mut Test) {
    setup(test, MINT, test.program_id(), BOB_FEE_ALLOWANCE, false);

    test.send(transfer(test, BOB_FEE_ALLOWANCE + 1))
        .fails(TOKEN_INSUFFICIENT_FUNDS);
    assert_eq!(tokens(test, token_account(test, BOB, MINT)), BOB_TOKENS);
    assert_eq!(bob_wsol(test), BOB_WSOL);
    assert_eq!(count(test, MINT), 0);

    test.send(transfer(test, BOB_FEE_ALLOWANCE)).succeeds();
    assert_eq!(
        tokens(test, token_account(test, ALICE, MINT)),
        BOB_FEE_ALLOWANCE
    );
    assert_eq!(delegate_wsol(test), BOB_FEE_ALLOWANCE);
}

/// Bob has not approved the delegate PDA to spend his wrapped SOL, so the
/// hook cannot collect the fee, and the transfer of the token fails with it.
#[quasar_test]
fn a_transfer_fails_when_the_sender_has_not_approved_the_delegate(test: &mut Test) {
    setup(test, MINT, test.program_id(), 0, false);

    test.send(transfer(test, 40)).fails(TOKEN_OWNER_MISMATCH);

    assert_eq!(tokens(test, token_account(test, BOB, MINT)), BOB_TOKENS);
    assert_eq!(bob_wsol(test), BOB_WSOL);
    assert_eq!(count(test, MINT), 0);
}

/// The count is a `u64`, so it passes 255, the most a one-byte count could
/// hold, and the token can still be transferred.
#[quasar_test]
fn a_token_can_be_transferred_more_than_255_times(test: &mut Test) {
    setup(test, MINT, test.program_id(), BOB_FEE_ALLOWANCE, false);

    for _ in 0..256 {
        test.send(transfer(test, 1)).succeeds();
    }

    assert_eq!(count(test, MINT), 256);
    assert_eq!(delegate_wsol(test), 256);
}

/// Each mint has its own counter, so a transfer of one token does not change
/// the count of another.
#[quasar_test]
fn each_token_has_its_own_counter(test: &mut Test) {
    setup(test, MINT, test.program_id(), BOB_FEE_ALLOWANCE, false);
    add_mint(test, SECOND_MINT, test.program_id());
    test.send(InitializeExtraAccountMetaListInstruction {
        payer: PAYER,
        mint: SECOND_MINT,
    })
    .succeeds();

    test.send(transfer(test, 40)).succeeds();

    assert_eq!(count(test, MINT), 1);
    assert_eq!(count(test, SECOND_MINT), 0);
}

/// No transfer is happening. Mallory sends the hook instruction herself,
/// naming Bob's accounts. The hook refuses: only the Token Extensions
/// Program, in the middle of a transfer, may run it. Otherwise anyone could
/// make Bob pay the fee without a token moving.
#[quasar_test]
fn hook_refuses_a_call_outside_a_transfer(test: &mut Test) {
    setup(test, MINT, test.program_id(), BOB_FEE_ALLOWANCE, false);

    test.send(hook_call(test, MINT, WSOL_MINT, BOB_FEE_ALLOWANCE))
        .fails_with(TransferError::IsNotCurrentlyTransferring);

    assert_eq!(bob_wsol(test), BOB_WSOL);
    assert_eq!(count(test, MINT), 0);
}

/// Mallory creates her own token, with her own program as its transfer hook,
/// and opens an account for it in Bob's name. When she sends that token to
/// Bob's account, the Token Extensions Program marks both accounts as
/// transferring and calls her program, which calls this hook claiming Bob is
/// paying to transfer `BOB_FEE_ALLOWANCE` tokens. Bob signed nothing. The
/// hook refuses, because the token being transferred does not use this hook.
#[quasar_test]
fn hook_refuses_a_mint_that_uses_another_hook_program(test: &mut Test) {
    setup(test, MINT, MALLORYS_HOOK_PROGRAM, BOB_FEE_ALLOWANCE, true);

    test.send(hook_call(test, MINT, WSOL_MINT, BOB_FEE_ALLOWANCE))
        .fails_with(TransferError::MintDoesNotUseThisHook);

    assert_eq!(bob_wsol(test), BOB_WSOL);
}

/// The same call for a mint that does use this hook is the call the Token
/// Extensions Program makes during a transfer, and it charges the fee.
#[quasar_test]
fn hook_charges_the_sender_of_a_mint_that_uses_this_hook(test: &mut Test) {
    setup(test, MINT, test.program_id(), BOB_FEE_ALLOWANCE, true);

    test.send(hook_call(test, MINT, WSOL_MINT, BOB_FEE_ALLOWANCE))
        .succeeds();

    assert_eq!(bob_wsol(test), BOB_WSOL - BOB_FEE_ALLOWANCE);
    assert_eq!(delegate_wsol(test), BOB_FEE_ALLOWANCE);
    assert_eq!(count(test, MINT), 1);
}

/// While Bob's transfer is running, the hook is called with Alice named as
/// the owner who pays. Alice has approved the delegate PDA too, but the
/// source token account is Bob's, so the hook refuses to charge her.
#[quasar_test]
fn hook_refuses_an_owner_who_does_not_own_the_source_token_account(test: &mut Test) {
    const ALICE_WSOL: u64 = 2_000_000;
    setup(test, MINT, test.program_id(), BOB_FEE_ALLOWANCE, true);
    test.add(Wallet::new().at(ALICE));
    add_fee_token_account(test, ALICE, WSOL_MINT, ALICE_WSOL, BOB_FEE_ALLOWANCE);

    test.send(TransferHookInstruction {
        owner: ALICE,
        sender_wsol_token_account: fee_token_account(test, ALICE, WSOL_MINT),
        ..hook_call(test, MINT, WSOL_MINT, BOB_FEE_ALLOWANCE)
    })
    .fails(ProgramError::InvalidAccountData);

    assert_eq!(
        tokens(test, fee_token_account(test, ALICE, WSOL_MINT)),
        ALICE_WSOL
    );
    assert_eq!(count(test, MINT), 0);
}

/// The hook charges in wrapped SOL and refuses any other fee token, even
/// one Bob has approved the delegate PDA to spend.
#[quasar_test]
fn hook_refuses_a_fee_token_that_is_not_wrapped_sol(test: &mut Test) {
    setup(test, MINT, test.program_id(), BOB_FEE_ALLOWANCE, true);
    add_fee_token(test, OTHER_FEE_MINT, BOB_FEE_ALLOWANCE);

    test.send(hook_call(test, MINT, OTHER_FEE_MINT, BOB_FEE_ALLOWANCE))
        .fails_with(TransferError::FeeTokenIsNotWrappedSol);

    assert_eq!(
        tokens(test, fee_token_account(test, BOB, OTHER_FEE_MINT)),
        BOB_WSOL
    );
}

/// The hook adds to the counter it is passed, so it refuses any account in
/// the counter's place that is not the counter of the mint being
/// transferred. Here that account is the counter of another mint.
#[quasar_test]
fn hook_refuses_the_counter_of_another_mint(test: &mut Test) {
    setup(test, MINT, test.program_id(), BOB_FEE_ALLOWANCE, true);
    add_mint(test, SECOND_MINT, test.program_id());
    test.send(InitializeExtraAccountMetaListInstruction {
        payer: PAYER,
        mint: SECOND_MINT,
    })
    .succeeds();

    let mut instruction: Instruction = hook_call(test, MINT, WSOL_MINT, 1).into();
    instruction.accounts[COUNTER_ACCOUNT_INDEX].pubkey = counter(test, SECOND_MINT);
    test.send(instruction).fails_with(QuasarError::InvalidPda);

    assert_eq!(count(test, SECOND_MINT), 0);
    assert_eq!(bob_wsol(test), BOB_WSOL);
}

/// `initialize_extra_account_meta_list` refuses an address that holds no
/// mint, and creates neither account for it.
#[quasar_test]
fn initialize_refuses_an_account_that_is_not_a_mint(test: &mut Test) {
    test.add(Wallet::new().at(PAYER));
    test.add(Wallet::new().at(BOB));

    test.send(InitializeExtraAccountMetaListInstruction {
        payer: PAYER,
        mint: BOB,
    })
    .fails(ProgramError::Runtime("IllegalOwner".to_string()));

    assert!(test.account(meta_list(test, BOB)).is_none());
    assert!(test.account(counter(test, BOB)).is_none());
}
