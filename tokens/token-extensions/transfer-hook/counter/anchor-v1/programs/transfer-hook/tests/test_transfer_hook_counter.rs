use {
    anchor_lang::{
        solana_program::{instruction::Instruction, pubkey::Pubkey, system_program},
        InstructionData, ToAccountMetas,
    },
    borsh::BorshDeserialize,
    litesvm::LiteSVM,
    solana_keypair::Keypair,
    solana_kite::{
        create_wallet, send_transaction_from_instructions,
        token_extensions::{
            create_token_extensions_account, create_token_extensions_mint,
            mint_tokens_to_token_extensions_account, transfer_checked_token_extensions,
            MintExtension, TOKEN_EXTENSIONS_PROGRAM_ID,
        },
        transfer_hook::{build_hook_accounts, get_hook_accounts_address, HookAccount},
    },
    solana_signer::Signer,
};

/// Deserialize the CounterAccount (8-byte discriminator + fields).
#[derive(BorshDeserialize)]
struct CounterAccountData {
    _discriminator: [u8; 8],
    counter: u64,
    _bump: u8,
}

fn read_counter(svm: &LiteSVM, counter_pda: &Pubkey) -> u64 {
    let account = svm.get_account(counter_pda).unwrap();
    CounterAccountData::deserialize(&mut &account.data[..])
        .unwrap()
        .counter
}

/// The counter for one token: seeds "counter" and the mint address.
fn counter_address(mint: &Pubkey, program_id: &Pubkey) -> Pubkey {
    Pubkey::find_program_address(&[b"counter", mint.as_ref()], program_id).0
}

fn associated_token_program_id() -> Pubkey {
    "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL"
        .parse()
        .unwrap()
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
fn test_transfer_hook_counter() {
    let (mut svm, program_id, payer) = setup();
    let decimals: u8 = 9;

    // Step 1: Create mint with TransferHook extension via kite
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

    let extra_account_meta_list = get_hook_accounts_address(&mint, &program_id);
    // Each token has its own counter, at seeds "counter" and the mint address.
    let counter_pda = counter_address(&mint, &program_id);

    // Step 2: Create token accounts and mint tokens
    let recipient = Keypair::new();
    let amount: u64 = 100 * 10u64.pow(decimals as u32);

    let source_ata =
        create_token_extensions_account(&mut svm, &payer.pubkey(), &mint, &payer, None).unwrap();
    svm.expire_blockhash();

    let dest_ata =
        create_token_extensions_account(&mut svm, &recipient.pubkey(), &mint, &payer, None)
            .unwrap();
    svm.expire_blockhash();

    mint_tokens_to_token_extensions_account(&mut svm, &mint, &source_ata, amount, &payer, None)
        .unwrap();
    svm.expire_blockhash();

    // Step 3: Initialize ExtraAccountMetaList (also creates counter PDA)
    let init_extra_ix = Instruction::new_with_bytes(
        program_id,
        &transfer_hook::instruction::InitializeExtraAccountMetaList {}.data(),
        transfer_hook::accounts::InitializeExtraAccountMetaListAccountConstraints {
            payer: payer.pubkey(),
            extra_account_meta_list,
            mint,
            counter_account: counter_pda,
            token_program: TOKEN_EXTENSIONS_PROGRAM_ID,
            associated_token_program: associated_token_program_id(),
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
    svm.expire_blockhash();

    // Step 4: Transfer with hook (this triggers the counter increment)
    let transfer_amount: u64 = 1 * 10u64.pow(decimals as u32);
    let extra_accounts = build_hook_accounts(
        &mint,
        &program_id,
        &[HookAccount {
            pubkey: counter_pda,
            is_signer: false,
            is_writable: true,
        }],
    );
    transfer_checked_token_extensions(
        &mut svm,
        &source_ata,
        &mint,
        &dest_ata,
        &payer,
        transfer_amount,
        decimals,
        &extra_accounts,
        None,
    )
    .unwrap();
    svm.expire_blockhash();

    // The hook writes the incremented count back, so it survives the transfer.
    let counter_after = read_counter(&svm, &counter_pda);
    assert_eq!(counter_after, 1, "hook should have recorded one transfer");

    // Step 5: Try calling transfer_hook directly (should fail - not transferring)
    let direct_hook_ix = Instruction::new_with_bytes(
        program_id,
        &transfer_hook::instruction::TransferHook { amount: 1 }.data(),
        transfer_hook::accounts::TransferHookAccountConstraints {
            source_token: source_ata,
            mint,
            destination_token: dest_ata,
            owner: payer.pubkey(),
            extra_account_meta_list,
            counter_account: counter_pda,
        }
        .to_account_metas(None),
    );
    let result = send_transaction_from_instructions(
        &mut svm,
        vec![direct_hook_ix],
        &[&payer],
        &payer.pubkey(),
        None,
    );
    assert!(
        result.is_err(),
        "Calling transfer_hook directly should fail because token is not transferring"
    );
}

/// Create a token that uses the hook and set up its hook accounts. Returns
/// the mint, a funded token account owned by `payer`, and an empty token
/// account to receive transfers.
fn create_token_with_hook(
    svm: &mut LiteSVM,
    program_id: &Pubkey,
    payer: &Keypair,
    decimals: u8,
) -> Result<(Pubkey, Pubkey, Pubkey), String> {
    let mint = create_token_extensions_mint(
        svm,
        payer,
        decimals,
        None,
        &[MintExtension::TransferHook {
            program_id: *program_id,
        }],
        None,
    )
    .unwrap();
    svm.expire_blockhash();

    let recipient = Keypair::new();
    let source = create_token_extensions_account(svm, &payer.pubkey(), &mint, payer, None).unwrap();
    svm.expire_blockhash();
    let destination =
        create_token_extensions_account(svm, &recipient.pubkey(), &mint, payer, None).unwrap();
    svm.expire_blockhash();
    mint_tokens_to_token_extensions_account(
        svm,
        &mint,
        &source,
        100 * 10u64.pow(decimals as u32),
        payer,
        None,
    )
    .unwrap();
    svm.expire_blockhash();

    let initialize_instruction = Instruction::new_with_bytes(
        *program_id,
        &transfer_hook::instruction::InitializeExtraAccountMetaList {}.data(),
        transfer_hook::accounts::InitializeExtraAccountMetaListAccountConstraints {
            payer: payer.pubkey(),
            extra_account_meta_list: get_hook_accounts_address(&mint, program_id),
            mint,
            counter_account: counter_address(&mint, program_id),
            token_program: TOKEN_EXTENSIONS_PROGRAM_ID,
            associated_token_program: associated_token_program_id(),
            system_program: system_program::id(),
        }
        .to_account_metas(None),
    );
    send_transaction_from_instructions(
        svm,
        vec![initialize_instruction],
        &[payer],
        &payer.pubkey(),
        None,
    )
    .map_err(|error| format!("{error:?}"))?;
    svm.expire_blockhash();

    Ok((mint, source, destination))
}

/// Two tokens use this hook program. With one counter shared by the whole
/// program, whoever set up their token first owned the only counter: setting
/// up a second token failed because the counter already existed, so no other
/// token could ever use the program. Each token now has its own counter, and
/// a transfer of one token leaves the other token's count alone.
#[test]
fn test_each_token_has_its_own_counter() {
    let (mut svm, program_id, payer) = setup();
    let decimals: u8 = 9;

    let (first_mint, first_source, first_destination) =
        create_token_with_hook(&mut svm, &program_id, &payer, decimals)
            .expect("the first token sets up its hook accounts");
    let (second_mint, _second_source, _second_destination) =
        create_token_with_hook(&mut svm, &program_id, &payer, decimals)
            .expect("a second token sets up its hook accounts too");

    let first_counter = counter_address(&first_mint, &program_id);
    let second_counter = counter_address(&second_mint, &program_id);
    assert_ne!(first_counter, second_counter);

    // Transfer the first token once.
    let extra_accounts = build_hook_accounts(
        &first_mint,
        &program_id,
        &[HookAccount {
            pubkey: first_counter,
            is_signer: false,
            is_writable: true,
        }],
    );
    transfer_checked_token_extensions(
        &mut svm,
        &first_source,
        &first_mint,
        &first_destination,
        &payer,
        10u64.pow(decimals as u32),
        decimals,
        &extra_accounts,
        None,
    )
    .unwrap();

    assert_eq!(read_counter(&svm, &first_counter), 1);
    assert_eq!(
        read_counter(&svm, &second_counter),
        0,
        "a transfer of the first token changed the second token's count"
    );
}
