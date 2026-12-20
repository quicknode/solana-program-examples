use {
    anchor_lang::{
        solana_program::{instruction::Instruction, pubkey::Pubkey, system_program},
        InstructionData, ToAccountMetas,
    },
    litesvm::LiteSVM,
    solana_keypair::Keypair,
    solana_kite::{
        create_wallet, send_transaction_from_instructions,
        token_extensions::TOKEN_EXTENSIONS_PROGRAM_ID,
    },
    solana_signer::Signer,
};

fn setup() -> (LiteSVM, Pubkey, Keypair) {
    let program_id = abl_token::id();
    let mut svm = LiteSVM::new();

    let program_bytes = include_bytes!("../../../target/deploy/abl_token.so");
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

/// `payer` creates the config and becomes the authority over every list.
fn init_config_instruction(program_id: &Pubkey, payer: &Pubkey) -> Instruction {
    let (config, _) = Pubkey::find_program_address(&[b"config"], program_id);
    Instruction::new_with_bytes(
        *program_id,
        &abl_token::instruction::InitConfig {}.data(),
        abl_token::accounts::InitConfigAccountConstraints {
            payer: *payer,
            config,
            program_data: program_data_address(program_id),
            system_program: system_program::id(),
        }
        .to_account_metas(None),
    )
}

#[test]
fn test_init_config_and_init_mint() {
    let (mut svm, program_id, payer) = setup();
    let mint_keypair = Keypair::new();

    // Derive PDAs
    let (config_pda, _) = Pubkey::find_program_address(&[b"config"], &program_id);
    let (extra_account_meta_list, _) = Pubkey::find_program_address(
        &[b"extra-account-metas", mint_keypair.pubkey().as_ref()],
        &program_id,
    );

    // Step 1: Initialize config
    let init_config_ix = Instruction::new_with_bytes(
        program_id,
        &abl_token::instruction::InitConfig {}.data(),
        abl_token::accounts::InitConfigAccountConstraints {
            payer: payer.pubkey(),
            config: config_pda,
            program_data: program_data_address(&program_id),
            system_program: system_program::id(),
        }
        .to_account_metas(None),
    );
    send_transaction_from_instructions(
        &mut svm,
        vec![init_config_ix],
        &[&payer],
        &payer.pubkey(),
        None,
    )
    .unwrap();
    svm.expire_blockhash();

    // Step 2: Initialize mint with transfer hook and metadata
    let init_mint_args = abl_token::instructions::InitMintArgs {
        name: "Test Token".to_string(),
        symbol: "TEST".to_string(),
        uri: "https://test.com".to_string(),
        decimals: 6,
        mint_authority: payer.pubkey(),
        freeze_authority: payer.pubkey(),
        permanent_delegate: payer.pubkey(),
        transfer_hook_authority: payer.pubkey(),
        mode: abl_token::Mode::Allow,
        threshold: 0,
    };
    let init_mint_ix = Instruction::new_with_bytes(
        program_id,
        &abl_token::instruction::InitMint {
            args: init_mint_args,
        }
        .data(),
        abl_token::accounts::InitMintAccountConstraints {
            payer: payer.pubkey(),
            mint: mint_keypair.pubkey(),
            extra_metas_account: extra_account_meta_list,
            system_program: system_program::id(),
            token_program: TOKEN_EXTENSIONS_PROGRAM_ID,
        }
        .to_account_metas(None),
    );
    send_transaction_from_instructions(
        &mut svm,
        vec![init_mint_ix],
        &[&payer, &mint_keypair],
        &payer.pubkey(),
        None,
    )
    .unwrap();
}

/// `ABListError::NotUpgradeAuthority`: Anchor numbers custom errors from 6000.
const NOT_UPGRADE_AUTHORITY: u32 = 6004;

/// Maria deploys the program, so she is its upgrade authority. Before she has
/// created the config, Mallory calls `init_config`. The config's authority
/// decides which wallets are allowed or blocked for every token that uses
/// this program, so if the first caller became the authority Mallory would
/// control them all. Only the upgrade authority may create the config.
#[test]
fn test_only_the_upgrade_authority_creates_the_config() {
    let (mut svm, program_id, maria) = setup();
    let mallory = create_wallet(&mut svm, 10_000_000_000).unwrap();
    let (config, _) = Pubkey::find_program_address(&[b"config"], &program_id);

    let result = send_transaction_from_instructions(
        &mut svm,
        vec![init_config_instruction(&program_id, &mallory.pubkey())],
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
        svm.get_account(&config).is_none(),
        "Mallory created the config"
    );

    // Maria creates the config and is recorded as the authority, right after
    // the 8-byte discriminator.
    send_transaction_from_instructions(
        &mut svm,
        vec![init_config_instruction(&program_id, &maria.pubkey())],
        &[&maria],
        &maria.pubkey(),
        None,
    )
    .unwrap();
    let config_account = svm.get_account(&config).expect("config exists");
    assert_eq!(&config_account.data[8..40], maria.pubkey().as_ref());
}
