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
        create_wallet, get_token_account_balance, send_transaction_from_instructions,
        token_extensions::{
            create_token_extensions_account, create_token_extensions_mint,
            mint_tokens_to_token_extensions_account, transfer_checked_token_extensions,
            MintExtension, TOKEN_EXTENSIONS_PROGRAM_ID,
        },
        transfer_hook::{build_hook_accounts, get_hook_accounts_address, HookAccount},
    },
    solana_signer::Signer,
};

fn setup() -> (LiteSVM, Pubkey, Keypair) {
    let program_id = transfer_switch::id();
    let mut svm = LiteSVM::new();

    let program_bytes = include_bytes!("../../../target/deploy/transfer_switch.so");
    svm.add_program(program_id, program_bytes).unwrap();

    // `payer` deployed the program, so it is the program's upgrade authority.
    let payer = create_wallet(&mut svm, 10_000_000_000).unwrap();
    set_upgrade_authority(&mut svm, &program_id, &payer.pubkey());
    (svm, program_id, payer)
}

/// The loader that owns every upgradeable program and its `ProgramData`
/// account.
const UPGRADEABLE_LOADER_ID: Pubkey =
    Pubkey::from_str_const("BPFLoaderUpgradeab1e11111111111111111111111");

/// The `ProgramData` account the loader keeps for `program_id`.
fn program_data_address(program_id: &Pubkey) -> Pubkey {
    Pubkey::find_program_address(&[program_id.as_ref()], &UPGRADEABLE_LOADER_ID).0
}

/// LiteSVM deploys programs with no upgrade authority. This writes
/// `upgrade_authority` into the program's `ProgramData` account, as a real
/// deploy by that wallet would. The layout is a 4-byte tag, an 8-byte slot, a
/// 1-byte "has authority" flag, then the authority's address.
fn set_upgrade_authority(svm: &mut LiteSVM, program_id: &Pubkey, upgrade_authority: &Pubkey) {
    let program_data = program_data_address(program_id);
    let mut account = svm
        .get_account(&program_data)
        .expect("LiteSVM creates the ProgramData account");
    account.data[12] = 1;
    account.data[13..45].copy_from_slice(upgrade_authority.as_ref());
    svm.set_account(program_data, account).unwrap();
}

/// `admin` names `new_admin` as the admin.
fn configure_admin_instruction(
    program_id: &Pubkey,
    admin: &Pubkey,
    new_admin: &Pubkey,
) -> Instruction {
    let (admin_config, _) = Pubkey::find_program_address(&[b"admin-config"], program_id);
    Instruction::new_with_bytes(
        *program_id,
        &transfer_switch::instruction::ConfigureAdmin {}.data(),
        transfer_switch::accounts::ConfigureAdminAccountConstraints {
            admin: *admin,
            new_admin: *new_admin,
            admin_config,
            program_data: program_data_address(program_id),
            system_program: system_program::id(),
        }
        .to_account_metas(None),
    )
}

#[test]
fn test_transfer_switch() {
    let (mut svm, program_id, payer) = setup();
    let sender = create_wallet(&mut svm, 10_000_000_000).unwrap();
    let recipient = Keypair::new();
    let decimals: u8 = 9;

    // Derive PDAs
    let (admin_config, _) = Pubkey::find_program_address(&[b"admin-config"], &program_id);
    let (sender_switch, _) = Pubkey::find_program_address(&[sender.pubkey().as_ref()], &program_id);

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

    let extra_account_meta_list = get_hook_accounts_address(&mint, &program_id);

    // Step 2: Create token accounts and mint tokens
    let amount: u64 = 100 * 10u64.pow(decimals as u32);
    let source_ata =
        create_token_extensions_account(&mut svm, &sender.pubkey(), &mint, &payer, None).unwrap();
    svm.expire_blockhash();

    let dest_ata =
        create_token_extensions_account(&mut svm, &recipient.pubkey(), &mint, &payer, None)
            .unwrap();
    svm.expire_blockhash();

    mint_tokens_to_token_extensions_account(&mut svm, &mint, &source_ata, amount, &payer, None)
        .unwrap();
    svm.expire_blockhash();

    // Step 3: Configure admin
    let configure_admin_ix = Instruction::new_with_bytes(
        program_id,
        &transfer_switch::instruction::ConfigureAdmin {}.data(),
        transfer_switch::accounts::ConfigureAdminAccountConstraints {
            admin: payer.pubkey(),
            new_admin: payer.pubkey(),
            admin_config,
            program_data: program_data_address(&program_id),
            system_program: system_program::id(),
        }
        .to_account_metas(None),
    );
    send_transaction_from_instructions(
        &mut svm,
        vec![configure_admin_ix],
        &[&payer],
        &payer.pubkey(),
        None,
    )
    .unwrap();
    svm.expire_blockhash();

    // Step 4: Initialize extra account metas list
    let init_extra_ix = Instruction::new_with_bytes(
        program_id,
        &transfer_switch::instruction::InitializeExtraAccountMetasList {}.data(),
        transfer_switch::accounts::InitializeExtraAccountMetasAccountConstraints {
            payer: payer.pubkey(),
            token_mint: mint,
            extra_account_metas_list: extra_account_meta_list,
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

    // Step 5: Turn transfers OFF for sender
    let switch_off_ix = Instruction::new_with_bytes(
        program_id,
        &transfer_switch::instruction::Switch { on: false }.data(),
        transfer_switch::accounts::SwitchAccountConstraints {
            admin: payer.pubkey(),
            wallet: sender.pubkey(),
            admin_config,
            wallet_switch: sender_switch,
            system_program: system_program::id(),
        }
        .to_account_metas(None),
    );
    send_transaction_from_instructions(
        &mut svm,
        vec![switch_off_ix],
        &[&payer],
        &payer.pubkey(),
        None,
    )
    .unwrap();
    svm.expire_blockhash();

    // Step 6: Try transfer - should FAIL (switch is off)
    let transfer_amount: u64 = 1 * 10u64.pow(decimals as u32);
    let extra_accounts = build_hook_accounts(
        &mint,
        &program_id,
        &[HookAccount {
            pubkey: sender_switch,
            is_signer: false,
            is_writable: false,
        }],
    );
    let result = transfer_checked_token_extensions(
        &mut svm,
        &source_ata,
        &mint,
        &dest_ata,
        &sender,
        transfer_amount,
        decimals,
        &extra_accounts,
        None,
    );
    assert!(result.is_err(), "Transfer should fail when switch is off");
    svm.expire_blockhash();

    // Step 7: Turn transfers ON for sender
    let switch_on_ix = Instruction::new_with_bytes(
        program_id,
        &transfer_switch::instruction::Switch { on: true }.data(),
        transfer_switch::accounts::SwitchAccountConstraints {
            admin: payer.pubkey(),
            wallet: sender.pubkey(),
            admin_config,
            wallet_switch: sender_switch,
            system_program: system_program::id(),
        }
        .to_account_metas(None),
    );
    send_transaction_from_instructions(
        &mut svm,
        vec![switch_on_ix],
        &[&payer],
        &payer.pubkey(),
        None,
    )
    .unwrap();
    svm.expire_blockhash();

    // Step 8: Transfer - should SUCCEED (switch is on)
    transfer_checked_token_extensions(
        &mut svm,
        &source_ata,
        &mint,
        &dest_ata,
        &sender,
        transfer_amount,
        decimals,
        &extra_accounts,
        None,
    )
    .unwrap();
}

/// The Token Extensions program's error when an extra account a transfer
/// passes is not the one the hook's extra account list resolves to
/// (`AccountResolutionError::IncorrectAccount`).
const INCORRECT_ACCOUNT: u32 = 2_724_315_840;

/// `TransferError::SwitchNotOn`: Anchor numbers custom errors from 6000.
const SWITCH_NOT_ON: u32 = 6001;

/// The admin turns `wallet`'s switch on or off.
fn switch_instruction(
    program_id: &Pubkey,
    admin: &Pubkey,
    wallet: &Pubkey,
    on: bool,
) -> Instruction {
    let (admin_config, _) = Pubkey::find_program_address(&[b"admin-config"], program_id);
    let (wallet_switch, _) = Pubkey::find_program_address(&[wallet.as_ref()], program_id);
    Instruction::new_with_bytes(
        *program_id,
        &transfer_switch::instruction::Switch { on }.data(),
        transfer_switch::accounts::SwitchAccountConstraints {
            admin: *admin,
            wallet: *wallet,
            admin_config,
            wallet_switch,
            system_program: system_program::id(),
        }
        .to_account_metas(None),
    )
}

/// Token Extensions `Approve`: `owner` lets `delegate` move up to `amount`
/// from `token_account`.
fn approve_instruction(
    token_account: &Pubkey,
    delegate: &Pubkey,
    owner: &Pubkey,
    amount: u64,
) -> Instruction {
    const APPROVE: u8 = 4;
    let mut data = vec![APPROVE];
    data.extend_from_slice(&amount.to_le_bytes());
    Instruction::new_with_bytes(
        TOKEN_EXTENSIONS_PROGRAM_ID,
        &data,
        vec![
            AccountMeta::new(*token_account, false),
            AccountMeta::new_readonly(*delegate, false),
            AccountMeta::new_readonly(*owner, true),
        ],
    )
}

/// The extra accounts a transfer passes to the hook, naming `wallet`'s switch.
fn hook_accounts_with_switch_of(
    mint: &Pubkey,
    program_id: &Pubkey,
    wallet: &Pubkey,
) -> Vec<AccountMeta> {
    let (wallet_switch, _) = Pubkey::find_program_address(&[wallet.as_ref()], program_id);
    build_hook_accounts(
        mint,
        program_id,
        &[HookAccount {
            pubkey: wallet_switch,
            is_signer: false,
            is_writable: false,
        }],
    )
}

/// Maria is the admin. She turned Mallory's switch off, so Mallory's tokens
/// should not move. Mallory has a second wallet whose switch is on. She
/// approves it as a delegate for her tokens and has the delegate sign the
/// transfer. The switch that counts is the one of the wallet that owns the
/// tokens, so the transfer is refused whichever switch the delegate names.
#[test]
fn test_delegate_cannot_move_tokens_of_a_wallet_whose_switch_is_off() {
    let (mut svm, program_id, maria) = setup();
    let mallory = create_wallet(&mut svm, 10_000_000_000).unwrap();
    let mallory_second_wallet = create_wallet(&mut svm, 10_000_000_000).unwrap();
    let recipient = Keypair::new();
    let decimals: u8 = 9;
    let amount: u64 = 100 * 10u64.pow(decimals as u32);
    let transfer_amount: u64 = 10u64.pow(decimals as u32);

    let mint = create_token_extensions_mint(
        &mut svm,
        &maria,
        decimals,
        None,
        &[MintExtension::TransferHook { program_id }],
        None,
    )
    .unwrap();
    let mallory_token_account =
        create_token_extensions_account(&mut svm, &mallory.pubkey(), &mint, &maria, None).unwrap();
    let recipient_token_account =
        create_token_extensions_account(&mut svm, &recipient.pubkey(), &mint, &maria, None)
            .unwrap();
    mint_tokens_to_token_extensions_account(
        &mut svm,
        &mint,
        &mallory_token_account,
        amount,
        &maria,
        None,
    )
    .unwrap();

    let (admin_config, _) = Pubkey::find_program_address(&[b"admin-config"], &program_id);
    let configure_admin_instruction = Instruction::new_with_bytes(
        program_id,
        &transfer_switch::instruction::ConfigureAdmin {}.data(),
        transfer_switch::accounts::ConfigureAdminAccountConstraints {
            admin: maria.pubkey(),
            new_admin: maria.pubkey(),
            admin_config,
            program_data: program_data_address(&program_id),
            system_program: system_program::id(),
        }
        .to_account_metas(None),
    );
    let initialize_extra_account_metas_instruction = Instruction::new_with_bytes(
        program_id,
        &transfer_switch::instruction::InitializeExtraAccountMetasList {}.data(),
        transfer_switch::accounts::InitializeExtraAccountMetasAccountConstraints {
            payer: maria.pubkey(),
            token_mint: mint,
            extra_account_metas_list: get_hook_accounts_address(&mint, &program_id),
            system_program: system_program::id(),
        }
        .to_account_metas(None),
    );
    send_transaction_from_instructions(
        &mut svm,
        vec![
            configure_admin_instruction,
            initialize_extra_account_metas_instruction,
            // Mallory's switch is off. Her second wallet's switch is on.
            switch_instruction(&program_id, &maria.pubkey(), &mallory.pubkey(), false),
            switch_instruction(
                &program_id,
                &maria.pubkey(),
                &mallory_second_wallet.pubkey(),
                true,
            ),
        ],
        &[&maria],
        &maria.pubkey(),
        None,
    )
    .unwrap();

    // Mallory approves her second wallet as a delegate.
    send_transaction_from_instructions(
        &mut svm,
        vec![approve_instruction(
            &mallory_token_account,
            &mallory_second_wallet.pubkey(),
            &mallory.pubkey(),
            amount,
        )],
        &[&mallory],
        &mallory.pubkey(),
        None,
    )
    .unwrap();

    // The delegate signs the transfer and names its own switch, which is on.
    let result = transfer_checked_token_extensions(
        &mut svm,
        &mallory_token_account,
        &mint,
        &recipient_token_account,
        &mallory_second_wallet,
        transfer_amount,
        decimals,
        &hook_accounts_with_switch_of(&mint, &program_id, &mallory_second_wallet.pubkey()),
        None,
    );
    let error = format!(
        "{:?}",
        result.expect_err("the delegate's switch must not stand in for Mallory's")
    );
    assert!(
        error.contains(&format!("Custom({INCORRECT_ACCOUNT})")),
        "unexpected error: {error}"
    );
    svm.expire_blockhash();

    // The delegate signs the transfer and names Mallory's switch, which is off.
    let result = transfer_checked_token_extensions(
        &mut svm,
        &mallory_token_account,
        &mint,
        &recipient_token_account,
        &mallory_second_wallet,
        transfer_amount,
        decimals,
        &hook_accounts_with_switch_of(&mint, &program_id, &mallory.pubkey()),
        None,
    );
    let error = format!("{:?}", result.expect_err("Mallory's switch is off"));
    assert!(
        error.contains(&format!("Custom({SWITCH_NOT_ON})")),
        "unexpected error: {error}"
    );
    assert_eq!(
        get_token_account_balance(&svm, &mallory_token_account).unwrap(),
        amount,
        "Mallory's tokens moved while her switch was off"
    );
    svm.expire_blockhash();

    // Once Maria turns Mallory's switch on, the delegate can move the tokens.
    send_transaction_from_instructions(
        &mut svm,
        vec![switch_instruction(
            &program_id,
            &maria.pubkey(),
            &mallory.pubkey(),
            true,
        )],
        &[&maria],
        &maria.pubkey(),
        None,
    )
    .unwrap();
    transfer_checked_token_extensions(
        &mut svm,
        &mallory_token_account,
        &mint,
        &recipient_token_account,
        &mallory_second_wallet,
        transfer_amount,
        decimals,
        &hook_accounts_with_switch_of(&mint, &program_id, &mallory.pubkey()),
        None,
    )
    .unwrap();
    assert_eq!(
        get_token_account_balance(&svm, &recipient_token_account).unwrap(),
        transfer_amount
    );
}

/// `TransferError::NotUpgradeAuthority`: Anchor numbers custom errors from 6000.
const NOT_UPGRADE_AUTHORITY: u32 = 6003;

/// Maria deploys the program, so she is its upgrade authority. Before she has
/// named an admin, Mallory calls `configure_admin` to name herself. If the
/// first caller became admin, Mallory would control every wallet's switch.
/// Only the upgrade authority may name the first admin.
#[test]
fn test_only_the_upgrade_authority_names_the_first_admin() {
    let (mut svm, program_id, maria) = setup();
    let mallory = create_wallet(&mut svm, 10_000_000_000).unwrap();
    let alice = create_wallet(&mut svm, 10_000_000_000).unwrap();
    let (admin_config, _) = Pubkey::find_program_address(&[b"admin-config"], &program_id);

    let result = send_transaction_from_instructions(
        &mut svm,
        vec![configure_admin_instruction(
            &program_id,
            &mallory.pubkey(),
            &mallory.pubkey(),
        )],
        &[&mallory],
        &mallory.pubkey(),
        None,
    );
    let error = format!(
        "{:?}",
        result.expect_err("Mallory is not the upgrade authority")
    );
    assert!(
        error.contains(&format!("Custom({NOT_UPGRADE_AUTHORITY})")),
        "unexpected error: {error}"
    );
    assert!(
        svm.get_account(&admin_config).is_none(),
        "Mallory created the admin config"
    );

    // Maria names herself admin.
    send_transaction_from_instructions(
        &mut svm,
        vec![configure_admin_instruction(
            &program_id,
            &maria.pubkey(),
            &maria.pubkey(),
        )],
        &[&maria],
        &maria.pubkey(),
        None,
    )
    .unwrap();

    // Mallory cannot turn a switch on, and Maria can.
    let result = send_transaction_from_instructions(
        &mut svm,
        vec![switch_instruction(
            &program_id,
            &mallory.pubkey(),
            &alice.pubkey(),
            true,
        )],
        &[&mallory],
        &mallory.pubkey(),
        None,
    );
    assert!(result.is_err(), "Mallory is not the admin");
    send_transaction_from_instructions(
        &mut svm,
        vec![switch_instruction(
            &program_id,
            &maria.pubkey(),
            &alice.pubkey(),
            true,
        )],
        &[&maria],
        &maria.pubkey(),
        None,
    )
    .unwrap();
}
