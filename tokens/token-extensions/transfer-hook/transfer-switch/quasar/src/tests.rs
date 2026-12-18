use {
    crate::cpi::{
        ConfigureAdminInstruction, InitializeExtraAccountMetasListInstruction, SwitchInstruction,
        TransferHookInstruction,
    },
    quasar_test::prelude::*,
};

// Deterministic addresses keep tests independent of discovery order.
const ADMIN: Pubkey = Pubkey::new_from_array([1; 32]);
const NEW_ADMIN: Pubkey = Pubkey::new_from_array([2; 32]);
const WALLET: Pubkey = Pubkey::new_from_array([3; 32]);
const MINT: Pubkey = Pubkey::new_from_array([4; 32]);
const SOURCE_TOKEN: Pubkey = Pubkey::new_from_array([5; 32]);
const DEST_TOKEN: Pubkey = Pubkey::new_from_array([6; 32]);

/// (admin_config, extra_account_metas_list, wallet_switch) PDAs. The program
/// derives these with raw seed literals, so the test mirrors the derivation.
fn pdas() -> (Pubkey, Pubkey, Pubkey) {
    let program_id: Pubkey = crate::ID.into();
    let (admin_config, _) = Pubkey::find_program_address(&[b"admin-config"], &program_id);
    let (meta_list, _) =
        Pubkey::find_program_address(&[b"extra-account-metas", MINT.as_ref()], &program_id);
    let (wallet_switch, _) = Pubkey::find_program_address(&[WALLET.as_ref()], &program_id);
    (admin_config, meta_list, wallet_switch)
}

fn hook_instruction(meta_list: Pubkey, wallet_switch: Pubkey) -> TransferHookInstruction {
    TransferHookInstruction {
        source_token_account: SOURCE_TOKEN,
        token_mint: MINT,
        receiver_token_account: DEST_TOKEN,
        wallet: WALLET,
        extra_account_metas_list: meta_list,
        wallet_switch,
        _amount: 100,
    }
}

#[quasar_test]
fn transfer_switch_gates_transfers_per_wallet(test: &mut Test) {
    test.add(Wallet::new().at(ADMIN));
    test.add(Wallet::new().at(NEW_ADMIN));
    test.add(TokenAccount::new(MINT, WALLET).at(SOURCE_TOKEN));
    let (admin_config, meta_list, wallet_switch) = pdas();

    // 1. Configure admin: the first caller installs NEW_ADMIN as the admin.
    test.send(ConfigureAdminInstruction {
        admin: ADMIN,
        new_admin: NEW_ADMIN,
        admin_config,
    })
    .succeeds();

    // 2. Initialize the extra account metas list.
    test.send(InitializeExtraAccountMetasListInstruction {
        payer: ADMIN,
        token_mint: MINT,
        extra_account_metas_list: meta_list,
    })
    .succeeds();

    // 3. Turn the switch ON for the wallet (NEW_ADMIN is now the admin).
    test.send(SwitchInstruction {
        admin: NEW_ADMIN,
        wallet: WALLET,
        admin_config,
        wallet_switch,
        on: 1,
    })
    .succeeds();

    // 4. Transfer hook with the switch ON succeeds.
    test.send(hook_instruction(meta_list, wallet_switch))
        .succeeds();

    // 5. Turn the switch OFF.
    test.send(SwitchInstruction {
        admin: NEW_ADMIN,
        wallet: WALLET,
        admin_config,
        wallet_switch,
        on: 0,
    })
    .succeeds();

    // 6. Transfer hook with the switch OFF is rejected.
    test.send(hook_instruction(meta_list, wallet_switch))
        .fails(ProgramError::InvalidArgument);
}

/// Mallory is an ordinary wallet whose switch the admin turned ON. Her
/// `wallet_switch` account has the same layout as the admin config: a public
/// key followed by a non-zero byte. She passes it as `admin_config` to pose as
/// the admin and turn ON the switch of a wallet the admin turned OFF. Only the
/// program's admin config account may authorize a switch.
#[quasar_test]
fn switch_refuses_an_admin_config_that_is_not_the_admin_config_account(test: &mut Test) {
    const MALLORY: Pubkey = Pubkey::new_from_array([7; 32]);

    test.add(Wallet::new().at(ADMIN));
    test.add(Wallet::new().at(NEW_ADMIN));
    test.add(Wallet::new().at(MALLORY));
    test.add(TokenAccount::new(MINT, WALLET).at(SOURCE_TOKEN));
    let (admin_config, meta_list, wallet_switch) = pdas();
    let program_id: Pubkey = crate::ID.into();
    let (mallory_switch, _) = Pubkey::find_program_address(&[MALLORY.as_ref()], &program_id);

    test.send(ConfigureAdminInstruction {
        admin: ADMIN,
        new_admin: NEW_ADMIN,
        admin_config,
    })
    .succeeds();
    test.send(InitializeExtraAccountMetasListInstruction {
        payer: ADMIN,
        token_mint: MINT,
        extra_account_metas_list: meta_list,
    })
    .succeeds();

    // The admin allows Mallory to transfer and blocks WALLET.
    test.send(SwitchInstruction {
        admin: NEW_ADMIN,
        wallet: MALLORY,
        admin_config,
        wallet_switch: mallory_switch,
        on: 1,
    })
    .succeeds();
    test.send(SwitchInstruction {
        admin: NEW_ADMIN,
        wallet: WALLET,
        admin_config,
        wallet_switch,
        on: 0,
    })
    .succeeds();

    // Mallory signs as "admin" and presents her own switch account as the
    // admin config.
    test.send(SwitchInstruction {
        admin: MALLORY,
        wallet: WALLET,
        admin_config: mallory_switch,
        wallet_switch,
        on: 1,
    })
    .fails(ProgramError::InvalidSeeds);

    // WALLET is still blocked.
    test.send(hook_instruction(meta_list, wallet_switch))
        .fails(ProgramError::InvalidArgument);
}

/// Maria (NEW_ADMIN) turned WALLET's switch off, so WALLET's tokens should not
/// move. Mallory controls WALLET and a second wallet whose switch is on. She
/// approves the second wallet as a delegate for WALLET's tokens and has it
/// sign the transfer. The switch that counts is the one of the wallet that
/// owns the tokens, so the hook refuses whichever switch the delegate names.
#[quasar_test]
fn hook_refuses_a_delegate_when_the_token_owner_switch_is_off(test: &mut Test) {
    const DELEGATE: Pubkey = Pubkey::new_from_array([8; 32]);

    test.add(Wallet::new().at(ADMIN));
    test.add(Wallet::new().at(NEW_ADMIN));
    test.add(TokenAccount::new(MINT, WALLET).at(SOURCE_TOKEN));
    let (admin_config, meta_list, wallet_switch) = pdas();
    let program_id: Pubkey = crate::ID.into();
    let (delegate_switch, _) = Pubkey::find_program_address(&[DELEGATE.as_ref()], &program_id);

    test.send(ConfigureAdminInstruction {
        admin: ADMIN,
        new_admin: NEW_ADMIN,
        admin_config,
    })
    .succeeds();
    test.send(InitializeExtraAccountMetasListInstruction {
        payer: ADMIN,
        token_mint: MINT,
        extra_account_metas_list: meta_list,
    })
    .succeeds();

    // The extra account list tells Token Extensions to derive the switch
    // from the owner stored in the source token account: an account data
    // seed (type 4) on account 0, 32 bytes from offset 32.
    let meta_list_data = test.account(meta_list).expect("meta list exists").data;
    assert_eq!(meta_list_data[17..21], [4, 0, 32, 32]);

    test.send(SwitchInstruction {
        admin: NEW_ADMIN,
        wallet: WALLET,
        admin_config,
        wallet_switch,
        on: 0,
    })
    .succeeds();
    test.send(SwitchInstruction {
        admin: NEW_ADMIN,
        wallet: DELEGATE,
        admin_config,
        wallet_switch: delegate_switch,
        on: 1,
    })
    .succeeds();

    // The delegate is the transfer authority and names its own switch.
    test.send(TransferHookInstruction {
        wallet: DELEGATE,
        ..hook_instruction(meta_list, delegate_switch)
    })
    .fails(ProgramError::InvalidSeeds);

    // The delegate names WALLET's switch, which is off.
    test.send(TransferHookInstruction {
        wallet: DELEGATE,
        ..hook_instruction(meta_list, wallet_switch)
    })
    .fails(ProgramError::InvalidArgument);

    // Once the admin turns WALLET's switch on, the delegate may transfer.
    test.send(SwitchInstruction {
        admin: NEW_ADMIN,
        wallet: WALLET,
        admin_config,
        wallet_switch,
        on: 1,
    })
    .succeeds();
    test.send(TransferHookInstruction {
        wallet: DELEGATE,
        ..hook_instruction(meta_list, wallet_switch)
    })
    .succeeds();
}
