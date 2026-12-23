use {
    anchor_lang::{
        solana_program::{
            instruction::{AccountMeta, Instruction},
            pubkey::Pubkey,
            system_program,
        },
        InstructionData, ToAccountMetas,
    },
    litesvm::LiteSVM,
    solana_keypair::Keypair,
    solana_kite::{
        create_associated_token_account, create_token_mint, create_wallet,
        get_token_account_balance, mint_tokens_to_token_account,
        send_transaction_from_instructions,
        token_extensions::{
            create_token_extensions_account, create_token_extensions_mint, MintExtension,
        },
        transfer_hook::get_hook_accounts_address,
    },
    solana_signer::Signer,
    transfer_hook::WSOL_MINT,
};

/// `TransferError::MintDoesNotUseThisHook`: Anchor numbers custom errors from 6000.
const MINT_DOES_NOT_USE_THIS_HOOK: u32 = 6002;
/// `TransferError::FeeTokenIsNotWrappedSol`.
const FEE_TOKEN_IS_NOT_WRAPPED_SOL: u32 = 6004;

/// The counter for one token: seeds "counter" and the mint address.
fn counter_address(mint: &Pubkey, program_id: &Pubkey) -> Pubkey {
    Pubkey::find_program_address(&[b"counter", mint.as_ref()], program_id).0
}

fn setup() -> (LiteSVM, Pubkey, Keypair) {
    let program_id = transfer_hook::id();
    let mut svm = LiteSVM::new();

    let program_bytes = include_bytes!("../../../target/deploy/transfer_hook.so");
    svm.add_program(program_id, program_bytes).unwrap();

    let payer = create_wallet(&mut svm, 10_000_000_000).unwrap();
    (svm, program_id, payer)
}

#[test]
fn test_initialize_extra_account_meta_list() {
    let (mut svm, program_id, payer) = setup();
    let decimals: u8 = 9;

    // Step 1: Create mint with TransferHook extension
    let mint = create_token_extensions_mint(
        &mut svm,
        &payer,
        decimals,
        None,
        &[MintExtension::TransferHook {
            program_id: program_id,
        }],
        None,
    )
    .unwrap();
    svm.expire_blockhash();

    // PDAs
    let extra_account_meta_list = get_hook_accounts_address(&mint, &program_id);
    // Each token has its own counter, at seeds "counter" and the mint address.
    let counter_pda = counter_address(&mint, &program_id);

    // Step 2: Initialize ExtraAccountMetaList (also creates counter PDA)
    let init_extra_ix = Instruction::new_with_bytes(
        program_id,
        &transfer_hook::instruction::InitializeExtraAccountMetaList {}.data(),
        transfer_hook::accounts::InitializeExtraAccountMetaListAccountConstraints {
            payer: payer.pubkey(),
            extra_account_meta_list,
            mint,
            counter_account: counter_pda,
            system_program: system_program::id(),
        }
        .to_account_metas(None),
    );
    send_transaction_from_instructions(
        &mut svm,
        vec![init_extra_ix],
        &[&payer],
        &payer.pubkey(),
        None,
    )
    .unwrap();

    // Verify the ExtraAccountMetaList account was created
    let account = svm.get_account(&extra_account_meta_list);
    assert!(
        account.is_some(),
        "ExtraAccountMetaList account should exist after initialization"
    );

    // Verify the counter account was created
    let counter = svm.get_account(&counter_pda);
    assert!(
        counter.is_some(),
        "Counter account should exist after initialization"
    );
}

// ---------------------------------------------------------------------------
// The hook only charges for transfers of a mint that names this program as
// its transfer hook.
// ---------------------------------------------------------------------------

/// What Bob allowed the hook's delegate to take from his wrapped SOL token
/// account.
const BOB_FEE_ALLOWANCE: u64 = 1_000_000;
/// The wrapped SOL Bob holds, in lamports.
const BOB_WSOL: u64 = 5_000_000;

/// Where the fee token accounts sit in the hook's account list.
const WSOL_MINT_INDEX: usize = 5;
const DELEGATE_WSOL_TOKEN_ACCOUNT_INDEX: usize = 9;
const SENDER_WSOL_TOKEN_ACCOUNT_INDEX: usize = 10;

/// Offset of the first extension in a Token Extensions token account: the 165
/// byte base account, then one account-type byte.
const TOKEN_ACCOUNT_EXTENSIONS_START: usize = 166;
/// `ExtensionType::TransferHookAccount`.
const TRANSFER_HOOK_ACCOUNT_EXTENSION: u16 = 15;

/// Set the `transferring` flag on a token account, as the Token Extensions
/// program does on the source and destination for the length of its call into
/// the mint's transfer hook program.
fn mark_as_transferring(svm: &mut LiteSVM, token_account: &Pubkey) {
    let mut account = svm.get_account(token_account).unwrap();
    let mut offset = TOKEN_ACCOUNT_EXTENSIONS_START;
    loop {
        let extension_type = u16::from_le_bytes([account.data[offset], account.data[offset + 1]]);
        let length =
            u16::from_le_bytes([account.data[offset + 2], account.data[offset + 3]]) as usize;
        if extension_type == TRANSFER_HOOK_ACCOUNT_EXTENSION {
            account.data[offset + 4] = 1;
            break;
        }
        offset += 4 + length;
    }
    svm.set_account(*token_account, account).unwrap();
}

struct FeeScenario {
    svm: LiteSVM,
    program_id: Pubkey,
    mallory: Keypair,
    bob: Keypair,
    bob_wsol_token_account: Pubkey,
    delegate: Pubkey,
    delegate_wsol_token_account: Pubkey,
}

/// Token program `Approve`: `owner` lets `delegate` take up to `amount` from
/// `token_account`.
fn approve_instruction(
    token_account: Pubkey,
    delegate: Pubkey,
    owner: Pubkey,
    amount: u64,
) -> Instruction {
    // Instruction 4, then the amount.
    let mut data = vec![4u8];
    data.extend_from_slice(&amount.to_le_bytes());
    Instruction::new_with_bytes(
        anchor_spl::token::ID,
        &data,
        vec![
            AccountMeta::new(token_account, false),
            AccountMeta::new_readonly(delegate, false),
            AccountMeta::new_readonly(owner, true),
        ],
    )
}

/// Put the wrapped SOL mint at its real address. LiteSVM starts without it, so
/// this creates a mint with the same 9 decimals and copies it there.
fn add_wsol_mint(svm: &mut LiteSVM, payer: &Keypair) {
    let template_mint = create_token_mint(svm, payer, 9, None, None).unwrap();
    let wsol_mint_account = svm.get_account(&template_mint).unwrap();
    svm.set_account(WSOL_MINT, wsol_mint_account).unwrap();
}

/// Bob holds `BOB_WSOL` of wrapped SOL, the token the hook charges in, and has
/// approved the hook's delegate for `BOB_FEE_ALLOWANCE`, as every holder of a
/// token that uses this hook must.
fn fee_scenario() -> FeeScenario {
    let (mut svm, program_id, payer) = setup();
    let mallory = create_wallet(&mut svm, 10_000_000_000).unwrap();
    let bob = create_wallet(&mut svm, 10_000_000_000).unwrap();

    add_wsol_mint(&mut svm, &payer);
    let bob_wsol_token_account =
        create_associated_token_account(&mut svm, &bob.pubkey(), &WSOL_MINT, &payer, None).unwrap();
    let (delegate, _) = Pubkey::find_program_address(&[b"delegate"], &program_id);
    let delegate_wsol_token_account =
        create_associated_token_account(&mut svm, &delegate, &WSOL_MINT, &payer, None).unwrap();

    // Bob wraps SOL the way every wallet does: he sends lamports to his wrapped
    // SOL token account, then asks the token program to count them.
    // System program `Transfer`: instruction 2, then the lamports.
    let mut transfer_data = 2u32.to_le_bytes().to_vec();
    transfer_data.extend_from_slice(&BOB_WSOL.to_le_bytes());
    let transfer_instruction = Instruction::new_with_bytes(
        system_program::id(),
        &transfer_data,
        vec![
            AccountMeta::new(bob.pubkey(), true),
            AccountMeta::new(bob_wsol_token_account, false),
        ],
    );
    // Token program `SyncNative`: instruction 17.
    let sync_native_instruction = Instruction::new_with_bytes(
        anchor_spl::token::ID,
        &[17u8],
        vec![AccountMeta::new(bob_wsol_token_account, false)],
    );
    send_transaction_from_instructions(
        &mut svm,
        vec![
            transfer_instruction,
            sync_native_instruction,
            approve_instruction(
                bob_wsol_token_account,
                delegate,
                bob.pubkey(),
                BOB_FEE_ALLOWANCE,
            ),
        ],
        &[&bob],
        &bob.pubkey(),
        None,
    )
    .unwrap();

    FeeScenario {
        svm,
        program_id,
        mallory,
        bob,
        bob_wsol_token_account,
        delegate,
        delegate_wsol_token_account,
    }
}

/// Create a mint whose transfer hook is `hook_program`, give Bob and Mallory a
/// token account each, and put both accounts in the state they are in while the
/// Token Extensions program is calling `hook_program` for a transfer between
/// them. Returns the instruction that calls this program's hook, claiming Bob
/// is sending `amount`.
fn hook_call_naming_bob_as_sender(
    scenario: &mut FeeScenario,
    hook_program: Pubkey,
    amount: u64,
) -> Instruction {
    let mint = create_token_extensions_mint(
        &mut scenario.svm,
        &scenario.mallory,
        9,
        None,
        &[MintExtension::TransferHook {
            program_id: hook_program,
        }],
        None,
    )
    .unwrap();
    let bob_token_account = create_token_extensions_account(
        &mut scenario.svm,
        &scenario.bob.pubkey(),
        &mint,
        &scenario.mallory,
        None,
    )
    .unwrap();
    let mallory_token_account = create_token_extensions_account(
        &mut scenario.svm,
        &scenario.mallory.pubkey(),
        &mint,
        &scenario.mallory,
        None,
    )
    .unwrap();
    // Anyone can set up the hook accounts for a mint, so Mallory creates this
    // mint's ExtraAccountMetaList and counter.
    let counter_account = counter_address(&mint, &scenario.program_id);
    let initialize_instruction = Instruction::new_with_bytes(
        scenario.program_id,
        &transfer_hook::instruction::InitializeExtraAccountMetaList {}.data(),
        transfer_hook::accounts::InitializeExtraAccountMetaListAccountConstraints {
            payer: scenario.mallory.pubkey(),
            extra_account_meta_list: get_hook_accounts_address(&mint, &scenario.program_id),
            mint,
            counter_account,
            system_program: system_program::id(),
        }
        .to_account_metas(None),
    );
    let mallory = scenario.mallory.insecure_clone();
    send_transaction_from_instructions(
        &mut scenario.svm,
        vec![initialize_instruction],
        &[&mallory],
        &mallory.pubkey(),
        None,
    )
    .unwrap();
    mark_as_transferring(&mut scenario.svm, &bob_token_account);
    mark_as_transferring(&mut scenario.svm, &mallory_token_account);
    scenario.svm.expire_blockhash();

    Instruction::new_with_bytes(
        scenario.program_id,
        &transfer_hook::instruction::TransferHook { amount }.data(),
        transfer_hook::accounts::TransferHookAccountConstraints {
            source_token: bob_token_account,
            mint,
            destination_token: mallory_token_account,
            owner: scenario.bob.pubkey(),
            extra_account_meta_list: get_hook_accounts_address(&mint, &scenario.program_id),
            wsol_mint: WSOL_MINT,
            token_program: anchor_spl::token::ID,
            associated_token_program: anchor_spl::associated_token::ID,
            delegate: scenario.delegate,
            delegate_wsol_token_account: scenario.delegate_wsol_token_account,
            sender_wsol_token_account: scenario.bob_wsol_token_account,
            counter_account,
        }
        .to_account_metas(None),
    )
}

/// Mallory creates her own token, with her own program as its transfer hook,
/// and opens an account for it in Bob's name. When she sends that token to
/// Bob's account, the Token Extensions program marks both accounts as
/// transferring and calls her program, which calls this hook claiming Bob is
/// paying to transfer `BOB_FEE_ALLOWANCE` tokens. Bob signed nothing. The hook
/// must refuse, because the token being transferred does not use this hook.
#[test]
fn test_hook_refuses_a_mint_that_uses_another_hook_program() {
    let mut scenario = fee_scenario();
    let mallory_hook_program = Pubkey::new_unique();
    let instruction =
        hook_call_naming_bob_as_sender(&mut scenario, mallory_hook_program, BOB_FEE_ALLOWANCE);

    let mallory = scenario.mallory.insecure_clone();
    let result = send_transaction_from_instructions(
        &mut scenario.svm,
        vec![instruction],
        &[&mallory],
        &mallory.pubkey(),
        None,
    );

    let error = format!(
        "{:?}",
        result.expect_err("the mint's transfer hook is not this program")
    );
    let expected = MINT_DOES_NOT_USE_THIS_HOOK;
    assert!(
        error.contains(&format!("Custom({expected})")),
        "unexpected error: {error}"
    );
    assert_eq!(
        get_token_account_balance(&scenario.svm, &scenario.bob_wsol_token_account).unwrap(),
        BOB_WSOL,
        "Bob paid a fee for a transfer he never made"
    );
}

/// The same call for a mint that does use this hook is the call the Token
/// Extensions program makes during a real transfer, and it charges the fee.
#[test]
fn test_hook_charges_the_sender_of_a_mint_that_uses_this_hook() {
    let mut scenario = fee_scenario();
    let this_program = scenario.program_id;
    let instruction = hook_call_naming_bob_as_sender(&mut scenario, this_program, 40);

    let mallory = scenario.mallory.insecure_clone();
    send_transaction_from_instructions(
        &mut scenario.svm,
        vec![instruction],
        &[&mallory],
        &mallory.pubkey(),
        None,
    )
    .unwrap();

    assert_eq!(
        get_token_account_balance(&scenario.svm, &scenario.bob_wsol_token_account).unwrap(),
        BOB_WSOL - 40
    );
    assert_eq!(
        get_token_account_balance(&scenario.svm, &scenario.delegate_wsol_token_account).unwrap(),
        40
    );
}

/// The hook charges in wrapped SOL and refuses any other fee token. Mallory
/// creates a token of her own, worth nothing, and mints plenty of it to an
/// account of Bob's. Bob has approved the delegate to spend that token too.
/// The hook is then called for a transfer of a token that does use this hook,
/// with Mallory's token in the place of wrapped SOL and the matching fee token
/// accounts. The hook must refuse, or the fee would be paid in a token that is
/// worth nothing.
#[test]
fn test_hook_refuses_a_fee_token_that_is_not_wrapped_sol() {
    const BOB_WORTHLESS_TOKENS: u64 = 1_000_000_000;
    let mut scenario = fee_scenario();
    let mallory = scenario.mallory.insecure_clone();
    let bob = scenario.bob.insecure_clone();

    let worthless_mint = create_token_mint(&mut scenario.svm, &mallory, 9, None, None).unwrap();
    let bob_worthless_token_account = create_associated_token_account(
        &mut scenario.svm,
        &bob.pubkey(),
        &worthless_mint,
        &mallory,
        None,
    )
    .unwrap();
    mint_tokens_to_token_account(
        &mut scenario.svm,
        &worthless_mint,
        &bob_worthless_token_account,
        BOB_WORTHLESS_TOKENS,
        &mallory,
        None,
    )
    .unwrap();
    let delegate_worthless_token_account = create_associated_token_account(
        &mut scenario.svm,
        &scenario.delegate,
        &worthless_mint,
        &mallory,
        None,
    )
    .unwrap();
    send_transaction_from_instructions(
        &mut scenario.svm,
        vec![approve_instruction(
            bob_worthless_token_account,
            scenario.delegate,
            bob.pubkey(),
            BOB_WORTHLESS_TOKENS,
        )],
        &[&bob],
        &bob.pubkey(),
        None,
    )
    .unwrap();

    let this_program = scenario.program_id;
    let mut instruction = hook_call_naming_bob_as_sender(&mut scenario, this_program, 40);
    instruction.accounts[WSOL_MINT_INDEX].pubkey = worthless_mint;
    instruction.accounts[DELEGATE_WSOL_TOKEN_ACCOUNT_INDEX].pubkey =
        delegate_worthless_token_account;
    instruction.accounts[SENDER_WSOL_TOKEN_ACCOUNT_INDEX].pubkey = bob_worthless_token_account;

    let result = send_transaction_from_instructions(
        &mut scenario.svm,
        vec![instruction],
        &[&mallory],
        &mallory.pubkey(),
        None,
    );

    let error = format!(
        "{:?}",
        result.expect_err("the fee token is not wrapped SOL")
    );
    let expected = FEE_TOKEN_IS_NOT_WRAPPED_SOL;
    assert!(
        error.contains(&format!("Custom({expected})")),
        "unexpected error: {error}"
    );
    assert_eq!(
        get_token_account_balance(&scenario.svm, &bob_worthless_token_account).unwrap(),
        BOB_WORTHLESS_TOKENS,
        "the fee was paid in a token that is not wrapped SOL"
    );
    assert_eq!(
        get_token_account_balance(&scenario.svm, &scenario.bob_wsol_token_account).unwrap(),
        BOB_WSOL
    );
    assert_eq!(
        get_token_account_balance(&scenario.svm, &scenario.delegate_wsol_token_account).unwrap(),
        0
    );
}

/// Two tokens use this hook program. With one counter shared by the whole
/// program, whoever set up their token first owned the only counter: setting
/// up a second token failed because the counter already existed, so no other
/// token could ever use the program. Each token now has its own counter.
#[test]
fn test_a_second_token_sets_up_its_own_counter() {
    let (mut svm, program_id, payer) = setup();

    let mut counters = Vec::new();
    for _ in 0..2 {
        let mint = create_token_extensions_mint(
            &mut svm,
            &payer,
            9,
            None,
            &[MintExtension::TransferHook { program_id }],
            None,
        )
        .unwrap();
        svm.expire_blockhash();
        let counter_account = counter_address(&mint, &program_id);
        let initialize_instruction = Instruction::new_with_bytes(
            program_id,
            &transfer_hook::instruction::InitializeExtraAccountMetaList {}.data(),
            transfer_hook::accounts::InitializeExtraAccountMetaListAccountConstraints {
                payer: payer.pubkey(),
                extra_account_meta_list: get_hook_accounts_address(&mint, &program_id),
                mint,
                counter_account,
                system_program: system_program::id(),
            }
            .to_account_metas(None),
        );
        send_transaction_from_instructions(
            &mut svm,
            vec![initialize_instruction],
            &[&payer],
            &payer.pubkey(),
            None,
        )
        .expect("each token sets up its own hook accounts");
        svm.expire_blockhash();
        assert!(svm.get_account(&counter_account).is_some());
        counters.push(counter_account);
    }
    assert_ne!(counters[0], counters[1]);
}

/// The counter used to be one byte. After 255 transfers of a token the next
/// transfer made the count overflow, the hook failed, and the token could not
/// be transferred again by anyone. Here the count already stands at 255 and
/// the hook runs for one more transfer.
#[test]
fn test_hook_still_runs_after_255_transfers() {
    let mut scenario = fee_scenario();
    let this_program = scenario.program_id;
    let instruction = hook_call_naming_bob_as_sender(&mut scenario, this_program, 40);

    // The counter is the last account of the hook call. Its count follows the
    // 8-byte discriminator, lowest byte first.
    let counter_account = instruction.accounts.last().unwrap().pubkey;
    let mut counter = scenario.svm.get_account(&counter_account).unwrap();
    counter.data[8] = 255;
    scenario.svm.set_account(counter_account, counter).unwrap();

    let mallory = scenario.mallory.insecure_clone();
    send_transaction_from_instructions(
        &mut scenario.svm,
        vec![instruction],
        &[&mallory],
        &mallory.pubkey(),
        None,
    )
    .expect("the 256th transfer goes through");

    let counter = scenario.svm.get_account(&counter_account).unwrap();
    assert_eq!(
        u64::from_le_bytes(counter.data[8..16].try_into().unwrap()),
        256
    );
}
