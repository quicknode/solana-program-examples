use {
    anchor_lang::{
        solana_program::{instruction::Instruction, pubkey::Pubkey, system_program},
        InstructionData, ToAccountMetas,
    },
    anchor_spl::token_2022::spl_token_2022::{
        extension::{
            mint_close_authority::MintCloseAuthority, non_transferable::NonTransferable,
            BaseStateWithExtensions, StateWithExtensions,
        },
        state::Mint as MintState,
    },
    anchor_spl::token_interface::spl_pod::optional_keys::OptionalNonZeroPubkey,
    litesvm::LiteSVM,
    solana_keypair::Keypair,
    solana_kite::{
        create_wallet, send_transaction_from_instructions,
        token_extensions::{
            create_token_extensions_account, mint_tokens_to_token_extensions_account,
            transfer_checked_token_extensions, TOKEN_EXTENSIONS_PROGRAM_ID,
        },
    },
    solana_signer::Signer,
};

fn setup() -> (LiteSVM, Pubkey, Keypair) {
    let program_id = multiple_extensions::id();
    let mut svm = LiteSVM::new();

    let program_bytes = include_bytes!("../../../target/deploy/multiple_extensions.so");
    svm.add_program(program_id, program_bytes).unwrap();

    let payer = create_wallet(&mut svm, 10_000_000_000).unwrap();
    (svm, program_id, payer)
}

#[test]
fn test_create_mint_with_multiple_extensions_and_attempt_transfer() {
    let (mut svm, program_id, payer) = setup();
    let mint_keypair = Keypair::new();

    // Step 1: Create mint with MintCloseAuthority and NonTransferable extensions via our program
    let initialize_ix = Instruction::new_with_bytes(
        program_id,
        &multiple_extensions::instruction::Initialize {}.data(),
        multiple_extensions::accounts::InitializeAccountConstraints {
            payer: payer.pubkey(),
            mint_account: mint_keypair.pubkey(),
            token_program: TOKEN_EXTENSIONS_PROGRAM_ID,
            system_program: system_program::id(),
        }
        .to_account_metas(None),
    );
    send_transaction_from_instructions(
        &mut svm,
        vec![initialize_ix],
        &[&payer, &mint_keypair],
        &payer.pubkey(),
        None,
    )
    .unwrap();
    svm.expire_blockhash();

    // Verify the mint carries both extensions, with the payer as close authority
    let mint_account = svm
        .get_account(&mint_keypair.pubkey())
        .expect("Mint account should exist");
    assert_eq!(mint_account.owner, TOKEN_EXTENSIONS_PROGRAM_ID);
    // 165 base + 1 account type + (4 + 32) MintCloseAuthority + (4 + 0) NonTransferable
    assert_eq!(mint_account.data.len(), 206);

    let mint_state = StateWithExtensions::<MintState>::unpack(&mint_account.data).unwrap();
    assert!(mint_state.base.is_initialized);
    assert_eq!(mint_state.base.decimals, 2);
    let close_authority = mint_state.get_extension::<MintCloseAuthority>().unwrap();
    assert_eq!(
        close_authority.close_authority,
        OptionalNonZeroPubkey::try_from(Some(payer.pubkey())).unwrap()
    );
    // NonTransferable has no fields: its presence is what makes transfers fail below
    mint_state.get_extension::<NonTransferable>().unwrap();

    // Step 2: Create ATAs for sender and recipient
    let recipient = Keypair::new();
    let source_ata = create_token_extensions_account(
        &mut svm,
        &payer.pubkey(),
        &mint_keypair.pubkey(),
        &payer,
        None,
    )
    .unwrap();
    svm.expire_blockhash();

    let dest_ata = create_token_extensions_account(
        &mut svm,
        &recipient.pubkey(),
        &mint_keypair.pubkey(),
        &payer,
        None,
    )
    .unwrap();
    svm.expire_blockhash();

    // Step 3: Mint 1 token to sender
    mint_tokens_to_token_extensions_account(
        &mut svm,
        &mint_keypair.pubkey(),
        &source_ata,
        1,
        &payer,
        None,
    )
    .unwrap();
    svm.expire_blockhash();

    // Step 4: Attempt transfer - should fail because mint is NonTransferable
    let result = transfer_checked_token_extensions(
        &mut svm,
        &source_ata,
        &mint_keypair.pubkey(),
        &dest_ata,
        &payer,
        1,
        2, // decimals
        &[],
        None,
    );
    assert!(
        result.is_err(),
        "Transfer should fail because the mint is non-transferable"
    );
}
