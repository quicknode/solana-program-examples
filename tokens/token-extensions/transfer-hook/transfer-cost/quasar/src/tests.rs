use {
    crate::cpi::{InitializeExtraAccountMetaListInstruction, TransferHookInstruction},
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

/// Wrapped SOL, the token the fee is charged in.
const WSOL_MINT: Pubkey = Pubkey::from_str_const("So11111111111111111111111111111111111111112");

const DECIMALS: u8 = 2;
/// What Bob holds of the token before any transfer.
const BOB_TOKENS: u64 = 1_000;
/// What Bob holds of wrapped SOL, and how much of it he has approved the
/// hook's delegate to spend, as every holder of the token must.
const BOB_WSOL: u64 = 5_000_000;
const BOB_FEE_ALLOWANCE: u64 = 1_000_000;

/// `TokenError::OwnerMismatch`: the Token Program refuses a transfer signed
/// by an account that is neither the owner nor an approved delegate.
const TOKEN_OWNER_MISMATCH: ProgramError = ProgramError::Custom(4);

fn program_id() -> Pubkey {
    crate::ID
}

fn pda(seeds: &[&[u8]]) -> Pubkey {
    Pubkey::find_program_address(seeds, &program_id()).0
}

fn meta_list(mint: Pubkey) -> Pubkey {
    pda(&[b"extra-account-metas", mint.as_ref()])
}

/// Each token has its own counter.
fn counter(mint: Pubkey) -> Pubkey {
    pda(&[b"counter", mint.as_ref()])
}

/// The account the hook signs as to collect the fee.
fn delegate() -> Pubkey {
    pda(&[b"delegate"])
}

/// A wallet's wrapped SOL token account: its associated token account.
fn wsol_token_account(wallet: Pubkey) -> Pubkey {
    Pubkey::find_program_address(
        &[
            wallet.as_ref(),
            SPL_TOKEN_PROGRAM_ID.as_ref(),
            WSOL_MINT.as_ref(),
        ],
        &SPL_ASSOCIATED_TOKEN_PROGRAM_ID,
    )
    .0
}

/// A wallet's token account for `mint`. Any address will do, so derive one
/// that differs per wallet and mint.
fn token_account(wallet: Pubkey, mint: Pubkey) -> Pubkey {
    pda(&[b"test-token-account", wallet.as_ref(), mint.as_ref()])
}

/// Install a Token Extensions mint whose transfer hook is `hook_program`.
fn add_mint(test: &mut Test, mint: Pubkey, hook_program: Pubkey) {
    // The 82 bytes of a mint, padded to the 165 bytes of a token account.
    let mut data = vec![0u8; 165];
    data[0..4].copy_from_slice(&1u32.to_le_bytes()); // has a mint authority
    data[4..36].copy_from_slice(PAYER.as_ref());
    data[36..44].copy_from_slice(&(BOB_TOKENS).to_le_bytes()); // supply
    data[44] = DECIMALS;
    data[45] = 1; // initialized
    data.push(1); // account type: mint
                  // TransferHook extension: type 14, length 64, the address that may
                  // change the hook (none), then the hook program.
    data.extend_from_slice(&[14, 0, 64, 0]);
    data.extend_from_slice(&[0; 32]);
    data.extend_from_slice(hook_program.as_ref());
    test.set_account(Account::new(
        mint,
        SPL_TOKEN_2022_PROGRAM_ID,
        1_000_000_000,
        data,
    ));
}

/// Install `wallet`'s Token Extensions token account for `mint`.
/// `transferring` is the flag the Token Extensions program sets on the
/// source and destination for the length of its call into the hook.
fn add_token_account(
    test: &mut Test,
    wallet: Pubkey,
    mint: Pubkey,
    amount: u64,
    transferring: bool,
) {
    // 165 base bytes: mint, owner, amount, delegate, state, and the rest.
    let mut data = vec![0u8; 165];
    data[..32].copy_from_slice(mint.as_ref());
    data[32..64].copy_from_slice(wallet.as_ref());
    data[64..72].copy_from_slice(&amount.to_le_bytes());
    data[108] = 1; // state: initialized
    data.push(2); // account type: token account
                  // TransferHookAccount extension: type 15, length 1, the flag.
    data.extend_from_slice(&[15, 0, 1, 0, transferring as u8]);
    test.set_account(Account::new(
        token_account(wallet, mint),
        SPL_TOKEN_2022_PROGRAM_ID,
        1_000_000_000,
        data,
    ));
}

/// Install `wallet`'s wrapped SOL token account, holding `amount`, with the
/// hook's delegate approved to spend `allowance` of it.
fn add_wsol_token_account(test: &mut Test, wallet: Pubkey, amount: u64, allowance: u64) {
    let mut data = vec![0u8; 165];
    data[..32].copy_from_slice(WSOL_MINT.as_ref());
    data[32..64].copy_from_slice(wallet.as_ref());
    data[64..72].copy_from_slice(&amount.to_le_bytes());
    if allowance > 0 {
        data[72..76].copy_from_slice(&1u32.to_le_bytes()); // has a delegate
        data[76..108].copy_from_slice(delegate().as_ref());
        data[121..129].copy_from_slice(&allowance.to_le_bytes());
    }
    data[108] = 1; // state: initialized
    test.set_account(Account::new(
        wsol_token_account(wallet),
        SPL_TOKEN_PROGRAM_ID,
        1_000_000_000,
        data,
    ));
}

fn initialize(mint: Pubkey) -> InitializeExtraAccountMetaListInstruction {
    InitializeExtraAccountMetaListInstruction {
        payer: PAYER,
        extra_account_meta_list: meta_list(mint),
        mint,
        counter_account: counter(mint),
    }
}

/// Everything a transfer of `mint` from Bob to Alice needs: the mint, with
/// `hook_program` as its transfer hook; a token account each; the mint's
/// ExtraAccountMetaList and counter; wrapped SOL, with Bob's account holding
/// `BOB_WSOL` and the delegate approved for `bob_allowance`; and the
/// delegate's wrapped SOL account, which collects the fees.
///
/// `transferring` puts both token accounts in the state they are in while
/// the Token Extensions program is calling the hook.
fn setup(
    test: &mut Test,
    mint: Pubkey,
    hook_program: Pubkey,
    bob_allowance: u64,
    transferring: bool,
) {
    test.add(Wallet::new().at(PAYER));
    test.add(Wallet::new().at(BOB));
    add_mint(test, mint, hook_program);
    add_token_account(test, BOB, mint, BOB_TOKENS, transferring);
    add_token_account(test, ALICE, mint, 0, transferring);
    test.add(Mint::new(PAYER).at(WSOL_MINT).decimals(9));
    add_wsol_token_account(test, BOB, BOB_WSOL, bob_allowance);
    add_wsol_token_account(test, delegate(), 0, 0);
    // Anyone can set up the hook accounts for a mint.
    test.send(initialize(mint)).succeeds();
}

/// The call the Token Extensions program makes into the hook when Bob sends
/// `amount` of `mint` to Alice.
fn hook_call(mint: Pubkey, amount: u64) -> TransferHookInstruction {
    TransferHookInstruction {
        source_token: token_account(BOB, mint),
        mint,
        destination_token: token_account(ALICE, mint),
        owner: BOB,
        extra_account_meta_list: meta_list(mint),
        wsol_mint: WSOL_MINT,
        // The instruction works out the delegate's address from its seeds.
        delegate_wsol_token_account: wsol_token_account(delegate()),
        sender_wsol_token_account: wsol_token_account(BOB),
        counter_account: counter(mint),
        amount,
    }
}

/// Bob's instruction to the Token Extensions program: send `amount` of
/// `MINT` to Alice. After the four accounts of the transfer come the
/// accounts the mint's ExtraAccountMetaList names, the hook program and the
/// list itself. The Token Extensions program works out from the list which
/// accounts the hook needs, and fails if any is missing.
fn transfer(amount: u64) -> Instruction {
    let mut data = vec![12]; // TransferChecked
    data.extend_from_slice(&amount.to_le_bytes());
    data.push(DECIMALS);
    Instruction {
        program_id: SPL_TOKEN_2022_PROGRAM_ID,
        accounts: vec![
            AccountMeta::new(token_account(BOB, MINT), false),
            AccountMeta::new_readonly(MINT, false),
            AccountMeta::new(token_account(ALICE, MINT), false),
            AccountMeta::new_readonly(BOB, true),
            AccountMeta::new_readonly(WSOL_MINT, false),
            AccountMeta::new_readonly(SPL_TOKEN_PROGRAM_ID, false),
            AccountMeta::new_readonly(SPL_ASSOCIATED_TOKEN_PROGRAM_ID, false),
            AccountMeta::new(delegate(), false),
            AccountMeta::new(wsol_token_account(delegate()), false),
            AccountMeta::new(wsol_token_account(BOB), false),
            AccountMeta::new(counter(MINT), false),
            AccountMeta::new_readonly(program_id(), false),
            AccountMeta::new_readonly(meta_list(MINT), false),
        ],
        data,
    }
}

/// The amount a token account holds, which follows its mint and owner.
/// `Test::tokens` cannot read a token account that has extensions.
fn tokens(test: &Test, address: Pubkey) -> u64 {
    let data = test.account(address).expect("token account missing").data;
    u64::from_le_bytes(data[64..72].try_into().unwrap())
}

/// The count follows the counter's 8-byte header, lowest byte first.
fn count(test: &Test, mint: Pubkey) -> u64 {
    let data = test.account(counter(mint)).expect("counter missing").data;
    u64::from_le_bytes(data[8..16].try_into().unwrap())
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
/// ExtraAccountMetaList to work out which accounts to pass the hook. The
/// list must decode to the seven accounts the Anchor version of this program
/// stores, in the same order.
#[quasar_test]
fn extra_account_meta_list_decodes_to_the_accounts_the_hook_needs(test: &mut Test) {
    test.add(Wallet::new().at(PAYER));
    test.send(initialize(MINT)).succeeds();

    let metas = decode_extra_account_metas(&test.account(meta_list(MINT)).unwrap().data);
    assert_eq!(metas.len(), 7);

    // Accounts 5 to 7 are fixed addresses (0): the wrapped SOL mint, the
    // Token Program and the associated token program. None is written to.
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
    let from_seeds = |seeds: &[Seed]| ExtraAccountMeta::new_with_seeds(seeds, false, true).unwrap();
    // An account of the program at index 7, the associated token program.
    let associated_token_account = |seeds: &[Seed]| {
        ExtraAccountMeta::new_external_pda_with_seeds(7, seeds, false, true).unwrap()
    };
    let expected = [
        // 8: the delegate
        from_seeds(&[literal(b"delegate")]),
        // 9: the delegate's wrapped SOL token account. Its seeds are the
        // delegate (8), the Token Program (6) and the wrapped SOL mint (5).
        associated_token_account(&[account(8), account(6), account(5)]),
        // 10: the wrapped SOL token account of the owner (3), who pays
        associated_token_account(&[account(3), account(6), account(5)]),
        // 11: the counter of the mint (1)
        from_seeds(&[literal(b"counter"), account(1)]),
    ];
    assert_eq!(&metas[3..], &expected);
}

/// Bob sends Alice 40 of the token with an ordinary instruction to the Token
/// Extensions program. That program reads the mint's ExtraAccountMetaList,
/// finds the hook's accounts from it and calls the hook, which takes the fee
/// from Bob's wrapped SOL and counts the transfer.
#[quasar_test]
fn a_transfer_charges_the_sender_in_wrapped_sol(test: &mut Test) {
    setup(test, MINT, program_id(), BOB_FEE_ALLOWANCE, false);

    test.send(transfer(40)).succeeds();

    assert_eq!(tokens(test, token_account(BOB, MINT)), BOB_TOKENS - 40);
    assert_eq!(tokens(test, token_account(ALICE, MINT)), 40);
    // The fee is the amount transferred, in lamports of wrapped SOL.
    assert_eq!(tokens(test, wsol_token_account(BOB)), BOB_WSOL - 40);
    assert_eq!(tokens(test, wsol_token_account(delegate())), 40);
    assert_eq!(count(test, MINT), 1);
}

/// Bob has not approved the delegate to spend his wrapped SOL, so the hook
/// cannot collect the fee, and the transfer of the token fails with it.
#[quasar_test]
fn a_transfer_fails_when_the_sender_has_not_approved_the_delegate(test: &mut Test) {
    setup(test, MINT, program_id(), 0, false);

    test.send(transfer(40)).fails(TOKEN_OWNER_MISMATCH);

    assert_eq!(tokens(test, token_account(BOB, MINT)), BOB_TOKENS);
    assert_eq!(tokens(test, wsol_token_account(BOB)), BOB_WSOL);
    assert_eq!(count(test, MINT), 0);
}

/// No transfer is happening. Mallory sends the hook instruction herself,
/// naming Bob's accounts. The hook must refuse: only the Token Extensions
/// program, in the middle of a transfer, may run it. Otherwise anyone could
/// make Bob pay the fee without a token moving.
#[quasar_test]
fn hook_refuses_a_call_outside_a_transfer(test: &mut Test) {
    // The token accounts exist but are not being transferred from or to.
    setup(test, MINT, program_id(), BOB_FEE_ALLOWANCE, false);

    test.send(hook_call(MINT, BOB_FEE_ALLOWANCE))
        .fails_with(crate::TransferError::IsNotCurrentlyTransferring);

    assert_eq!(tokens(test, wsol_token_account(BOB)), BOB_WSOL);
    assert_eq!(count(test, MINT), 0);
}

/// Mallory creates her own token, with her own program as its transfer hook,
/// and opens an account for it in Bob's name. When she sends that token to
/// Bob's account, the Token Extensions program marks both accounts as
/// transferring and calls her program, which calls this hook claiming Bob is
/// paying to transfer `BOB_FEE_ALLOWANCE` tokens. Bob signed nothing. The
/// hook must refuse, because the token being transferred does not use this
/// hook.
#[quasar_test]
fn hook_refuses_a_mint_that_uses_another_hook_program(test: &mut Test) {
    const MALLORYS_MINT: Pubkey = Pubkey::new_from_array([6; 32]);
    const MALLORYS_HOOK_PROGRAM: Pubkey = Pubkey::new_from_array([7; 32]);
    setup(
        test,
        MALLORYS_MINT,
        MALLORYS_HOOK_PROGRAM,
        BOB_FEE_ALLOWANCE,
        true,
    );

    test.send(hook_call(MALLORYS_MINT, BOB_FEE_ALLOWANCE))
        .fails_with(crate::TransferError::MintDoesNotUseThisHook);

    assert_eq!(tokens(test, wsol_token_account(BOB)), BOB_WSOL);
}

/// The same call for a mint that does use this hook is the call the Token
/// Extensions program makes during a real transfer, and it charges the fee.
#[quasar_test]
fn hook_charges_the_sender_of_a_mint_that_uses_this_hook(test: &mut Test) {
    setup(test, MINT, program_id(), BOB_FEE_ALLOWANCE, true);

    test.send(hook_call(MINT, BOB_FEE_ALLOWANCE)).succeeds();

    assert_eq!(
        tokens(test, wsol_token_account(BOB)),
        BOB_WSOL - BOB_FEE_ALLOWANCE
    );
    assert_eq!(
        tokens(test, wsol_token_account(delegate())),
        BOB_FEE_ALLOWANCE
    );
}

/// The hook is called with the mint's ExtraAccountMetaList where the counter
/// belongs. The hook adds one to the bytes it treats as the count, which in
/// that account is the length of the list, and the Token Extensions program
/// could then no longer read the list: every transfer of the mint would fail
/// from then on. The hook must refuse any account but the counter.
#[quasar_test]
fn hook_refuses_a_counter_account_that_is_not_the_counter(test: &mut Test) {
    setup(test, MINT, program_id(), BOB_FEE_ALLOWANCE, true);
    let meta_list_before = test.account(meta_list(MINT)).unwrap().data;

    test.send(TransferHookInstruction {
        counter_account: meta_list(MINT),
        // The same account may not be passed twice as writable, so name
        // another address as the list.
        extra_account_meta_list: Pubkey::new_from_array([9; 32]),
        ..hook_call(MINT, 1)
    })
    .fails(ProgramError::InvalidSeeds);

    assert_eq!(
        test.account(meta_list(MINT)).unwrap().data,
        meta_list_before,
        "the mint's ExtraAccountMetaList was overwritten"
    );
}

/// Two tokens use this hook program. With one counter shared by the whole
/// program, whoever set up their token first owned the only counter: setting
/// up a second token failed because the counter already existed, so no other
/// token could ever use the program. Each token now has its own counter.
#[quasar_test]
fn a_second_token_sets_up_its_own_counter(test: &mut Test) {
    const SECOND_MINT: Pubkey = Pubkey::new_from_array([6; 32]);
    test.add(Wallet::new().at(PAYER));
    assert_ne!(counter(MINT), counter(SECOND_MINT));

    test.send(initialize(MINT)).succeeds();
    test.send(initialize(SECOND_MINT)).succeeds();

    assert!(test.account(counter(SECOND_MINT)).is_some());
}

/// The counter used to be one byte. After 255 transfers of a token the next
/// transfer made the count overflow, the hook failed, and the token could not
/// be transferred again by anyone. Here the count already stands at 255 and
/// the hook runs for one more transfer.
#[quasar_test]
fn hook_still_runs_after_255_transfers(test: &mut Test) {
    setup(test, MINT, program_id(), BOB_FEE_ALLOWANCE, true);
    let mut counter_account = test.account(counter(MINT)).unwrap();
    counter_account.data[8..16].copy_from_slice(&255u64.to_le_bytes());
    test.set_account(counter_account);

    test.send(hook_call(MINT, 1)).succeeds();

    assert_eq!(count(test, MINT), 256);
}
