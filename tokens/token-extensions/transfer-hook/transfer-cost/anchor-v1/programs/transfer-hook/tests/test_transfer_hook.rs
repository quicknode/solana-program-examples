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
};

/// `TransferError::MintDoesNotUseThisHook`: Anchor numbers custom errors from 6000.
const MINT_DOES_NOT_USE_THIS_HOOK: u32 = 6002;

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

/// What Bob allowed the hook's delegate to take from his fee token account.
const BOB_FEE_ALLOWANCE: u64 = 1_000_000;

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
    bob: Pubkey,
    fee_mint: Pubkey,
    bob_fee_token_account: Pubkey,
    delegate: Pubkey,
    delegate_fee_token_account: Pubkey,
}

/// Bob holds 5_000_000 of the fee token (the token the hook charges in, wSOL in
/// production) and has approved the hook's delegate for `BOB_FEE_ALLOWANCE`, as
/// every holder of a token that uses this hook must.
fn fee_scenario() -> FeeScenario {
    let (mut svm, program_id, payer) = setup();
    let mallory = create_wallet(&mut svm, 10_000_000_000).unwrap();
    let bob = create_wallet(&mut svm, 10_000_000_000).unwrap();

    let fee_mint = create_token_mint(&mut svm, &payer, 9, None, None).unwrap();
    let bob_fee_token_account =
        create_associated_token_account(&mut svm, &bob.pubkey(), &fee_mint, &payer, None).unwrap();
    mint_tokens_to_token_account(
        &mut svm,
        &fee_mint,
        &bob_fee_token_account,
        5_000_000,
        &payer,
        None,
    )
    .unwrap();

    let (delegate, _) = Pubkey::find_program_address(&[b"delegate"], &program_id);
    let delegate_fee_token_account =
        create_associated_token_account(&mut svm, &delegate, &fee_mint, &payer, None).unwrap();

    // Token program `Approve`: instruction 4, then the amount.
    let mut approve_data = vec![4u8];
    approve_data.extend_from_slice(&BOB_FEE_ALLOWANCE.to_le_bytes());
    let approve_instruction = Instruction::new_with_bytes(
        anchor_spl::token::ID,
        &approve_data,
        vec![
            AccountMeta::new(bob_fee_token_account, false),
            AccountMeta::new_readonly(delegate, false),
            AccountMeta::new_readonly(bob.pubkey(), true),
        ],
    );
    send_transaction_from_instructions(
        &mut svm,
        vec![approve_instruction],
        &[&bob],
        &bob.pubkey(),
        None,
    )
    .unwrap();

    FeeScenario {
        svm,
        program_id,
        mallory,
        bob: bob.pubkey(),
        fee_mint,
        bob_fee_token_account,
        delegate,
        delegate_fee_token_account,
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
        &scenario.bob,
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
            owner: scenario.bob,
            extra_account_meta_list: get_hook_accounts_address(&mint, &scenario.program_id),
            wsol_mint: scenario.fee_mint,
            token_program: anchor_spl::token::ID,
            associated_token_program: anchor_spl::associated_token::ID,
            delegate: scenario.delegate,
            delegate_wsol_token_account: scenario.delegate_fee_token_account,
            sender_wsol_token_account: scenario.bob_fee_token_account,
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
        get_token_account_balance(&scenario.svm, &scenario.bob_fee_token_account).unwrap(),
        5_000_000,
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
        get_token_account_balance(&scenario.svm, &scenario.bob_fee_token_account).unwrap(),
        5_000_000 - 40
    );
    assert_eq!(
        get_token_account_balance(&scenario.svm, &scenario.delegate_fee_token_account).unwrap(),
        40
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
