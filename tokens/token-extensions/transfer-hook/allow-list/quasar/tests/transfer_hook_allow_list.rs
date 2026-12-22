use {
    quasar_lang::{Address, ProgramError, client::Instruction, wrapper::ProgramId},
    quasar_spl::prelude::Token2022,
    quasar_test::Test,
    quasar_transfer_hook_allow_list::{ExecuteArgs, ID},
    solana_program_option::COption,
    solana_program_pack::Pack,
    spl_discriminator::{ArrayDiscriminator, SplDiscriminate},
    spl_tlv_account_resolution::{
        account::ExtraAccountMeta, seeds::Seed, state::ExtraAccountMetaList,
    },
    spl_token_interface::state::{Account as TokenAccount, AccountState, Mint},
    spl_type_length_value::state::TlvStateBorrowed,
};

// The harness runs each instruction directly, so these tests call the hook the
// way Token Extensions would during a transfer, with the accounts it would pass.

// Deterministic addresses keep tests independent of discovery order.
const SYSTEM: Address = Address::new_from_array([0; 32]);
const ISSUER: Address = Address::new_from_array([1; 32]);
const MINT: Address = Address::new_from_array([2; 32]);
const SOURCE_TOKEN: Address = Address::new_from_array([3; 32]);
const ATTACKER: Address = Address::new_from_array([4; 32]);
const OTHER_MINT: Address = Address::new_from_array([5; 32]);

const RECIPIENT_NOT_ALLOWED: ProgramError = ProgramError::Custom(6000);
const UNAUTHORIZED: ProgramError = ProgramError::Custom(6001);

fn pda(seeds: &[&[u8]]) -> Address {
    Address::find_program_address(seeds, &ID).0
}

fn meta_list(mint: &Address) -> Address {
    pda(&[b"extra-account-metas", mint.as_ref()])
}

fn allow_list(mint: &Address) -> Address {
    pda(&[b"allow_list", mint.as_ref()])
}

fn allowed_wallet(mint: &Address, wallet: &Address) -> Address {
    pda(&[b"allowed_wallet", mint.as_ref(), wallet.as_ref()])
}

/// Adds `key` as an empty system account unless the test already has it:
/// every account an instruction names must exist.
fn touch(t: &mut Test, key: Address) {
    if !t.state().iter().any(|(known, ..)| *known == key) {
        t.set(key, SYSTEM, 0, vec![]);
    }
}

/// The program, with Token-2022 state for the issuer's mints. The hook and
/// the allow list read that state, but never call Token-2022.
fn new_test() -> Test {
    let mut t = Test::new(ID, "quasar_transfer_hook_allow_list");
    touch(&mut t, SOURCE_TOKEN);
    t
}

/// A Token-2022 mint whose mint authority is `ISSUER`.
fn add_mint(t: &mut Test, mint: Address) {
    let mut data = vec![0; Mint::LEN];
    Mint {
        mint_authority: COption::Some(ISSUER),
        supply: 0,
        decimals: 9,
        is_initialized: true,
        freeze_authority: COption::None,
    }
    .pack_into_slice(&mut data);
    let lamports = t.rent(Mint::LEN);
    t.set(mint, Token2022::ID, lamports, data);
}

fn add_wallet(t: &mut Test, key: Address) {
    t.set(key, SYSTEM, 10_000_000_000, vec![]);
}

fn initialize(t: &mut Test, payer: Address, mint: Address) -> Instruction {
    touch(t, meta_list(&mint));
    touch(t, allow_list(&mint));
    let accounts = (payer, meta_list(&mint), mint, allow_list(&mint), SYSTEM);
    quasar_transfer_hook_allow_list::initialize_extra_account_meta_list::instruction(accounts, ())
}

fn allow(t: &mut Test, authority: Address, mint: Address, wallet: Address) -> Instruction {
    touch(t, allowed_wallet(&mint, &wallet));
    let accounts = (
        authority,
        mint,
        allow_list(&mint),
        wallet,
        allowed_wallet(&mint, &wallet),
        SYSTEM,
    );
    quasar_transfer_hook_allow_list::allow_wallet::instruction(accounts, ())
}

fn disallow(t: &mut Test, authority: Address, mint: Address, wallet: Address) -> Instruction {
    touch(t, allowed_wallet(&mint, &wallet));
    let accounts = (
        authority,
        mint,
        allow_list(&mint),
        wallet,
        allowed_wallet(&mint, &wallet),
    );
    quasar_transfer_hook_allow_list::disallow_wallet::instruction(accounts, ())
}

/// A Token-2022 token account of `mint` held by `wallet`.
fn add_token_account(t: &mut Test, mint: Address, wallet: Address) -> Address {
    let mut data = vec![0; TokenAccount::LEN];
    TokenAccount {
        mint,
        owner: wallet,
        state: AccountState::Initialized,
        ..TokenAccount::default()
    }
    .pack_into_slice(&mut data);
    let lamports = t.rent(TokenAccount::LEN);
    t.account_with(Token2022::ID, lamports, data)
}

/// A recipient wallet with a token account for `mint`; returns (wallet, token account).
fn add_recipient(t: &mut Test, mint: Address) -> (Address, Address) {
    let wallet = t.wallet(10_000_000_000);
    let token_account = add_token_account(t, mint, wallet);
    (wallet, token_account)
}

fn hook(t: &mut Test, mint: Address, wallet: Address, destination_token: Address) -> Instruction {
    touch(t, allowed_wallet(&mint, &wallet));
    let accounts = (
        SOURCE_TOKEN,
        mint,
        destination_token,
        ISSUER,
        meta_list(&mint),
        allowed_wallet(&mint, &wallet),
    );
    quasar_transfer_hook_allow_list::transfer_hook::instruction(
        accounts,
        ExecuteArgs { amount: 100 },
    )
}

/// An issuer with a mint whose allow list is set up.
fn setup() -> Test {
    let mut t = new_test();
    add_wallet(&mut t, ISSUER);
    add_mint(&mut t, MINT);
    let ix = initialize(&mut t, ISSUER, MINT);
    t.run(ix).succeeds();
    t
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
/// ExtraAccountMetaList to work out which AllowedWallet to pass the hook.
/// The list must decode to the seeds the Anchor version of this program
/// stores: "allowed_wallet", the address of account 1, which is the mint,
/// then the 32 bytes at offset 32 of account 2, which is the owner of the
/// destination token account.
#[test]
fn extra_account_meta_list_decodes_to_the_allowed_wallet_seeds() {
    let t = setup();

    let metas = decode_extra_account_metas(t.data(&meta_list(&MINT)));
    assert_eq!(metas.len(), 1);
    // 1: an account of this program, found from seeds.
    assert_eq!(metas[0].discriminator, 1);
    assert_eq!(
        Seed::unpack_address_config(&metas[0].address_config).unwrap(),
        vec![
            Seed::Literal {
                bytes: b"allowed_wallet".to_vec()
            },
            Seed::AccountKey { index: 1 },
            Seed::AccountData {
                account_index: 2,
                data_index: 32,
                length: 32
            },
        ]
    );
    assert!(!bool::from(metas[0].is_signer));
    assert!(!bool::from(metas[0].is_writable));
}

#[test]
fn transfer_to_an_allowed_wallet_succeeds() {
    let mut t = setup();
    let (wallet, token_account) = add_recipient(&mut t, MINT);
    let ix = allow(&mut t, ISSUER, MINT, wallet);
    t.run(ix).succeeds();

    let ix = hook(&mut t, MINT, wallet, token_account);
    t.run(ix).succeeds();
}

#[test]
fn transfer_to_a_wallet_not_on_the_list_is_rejected() {
    let mut t = setup();
    let (wallet, token_account) = add_recipient(&mut t, MINT);

    let ix = hook(&mut t, MINT, wallet, token_account);
    t.run(ix).fails(RECIPIENT_NOT_ALLOWED);
}

#[test]
fn disallowing_a_wallet_stops_transfers_to_it() {
    let mut t = setup();
    let (wallet, token_account) = add_recipient(&mut t, MINT);
    let ix = allow(&mut t, ISSUER, MINT, wallet);
    t.run(ix).succeeds();
    let ix = hook(&mut t, MINT, wallet, token_account);
    t.run(ix).succeeds();

    let ix = disallow(&mut t, ISSUER, MINT, wallet);
    t.run(ix).succeeds();

    let ix = hook(&mut t, MINT, wallet, token_account);
    t.run(ix).fails(RECIPIENT_NOT_ALLOWED);
    assert_eq!(t.lamports(&allowed_wallet(&MINT, &wallet)), 0);
}

/// The list has no size limit: each allowed wallet is its own account, so the
/// fiftieth costs the same as the first. The single-account design this
/// example replaced held eleven.
#[test]
fn the_list_holds_more_wallets_than_one_account_could() {
    let mut t = setup();
    let mut recipients = Vec::new();
    for _ in 0..50 {
        let recipient = add_recipient(&mut t, MINT);
        let ix = allow(&mut t, ISSUER, MINT, recipient.0);
        t.run(ix).succeeds();
        recipients.push(recipient);
    }

    for (wallet, token_account) in recipients {
        let ix = hook(&mut t, MINT, wallet, token_account);
        t.run(ix).succeeds();
    }
}

/// Allowing a wallet for one mint says nothing about another mint.
#[test]
fn an_allowed_wallet_is_allowed_for_one_mint_only() {
    let mut t = setup();
    add_mint(&mut t, OTHER_MINT);
    let ix = initialize(&mut t, ISSUER, OTHER_MINT);
    t.run(ix).succeeds();
    let (wallet, _) = add_recipient(&mut t, MINT);
    let ix = allow(&mut t, ISSUER, MINT, wallet);
    t.run(ix).succeeds();
    let other_token_account = add_token_account(&mut t, OTHER_MINT, wallet);

    let ix = hook(&mut t, OTHER_MINT, wallet, other_token_account);
    t.run(ix).fails(RECIPIENT_NOT_ALLOWED);
}

/// The hook reads the recipient from the destination token account, so the
/// AllowedWallet of some other wallet does not unlock a transfer.
#[test]
fn another_wallets_entry_does_not_unlock_a_transfer() {
    let mut t = setup();
    let (allowed, _) = add_recipient(&mut t, MINT);
    let (_, stranger_token_account) = add_recipient(&mut t, MINT);
    let ix = allow(&mut t, ISSUER, MINT, allowed);
    t.run(ix).succeeds();

    let ix = hook(&mut t, MINT, allowed, stranger_token_account);
    t.run(ix).fails(ProgramError::InvalidSeeds);
}

/// Only the mint authority can set up a mint's allow list, so nobody can
/// claim the list for a mint they do not issue.
#[test]
fn only_the_mint_authority_can_create_the_allow_list() {
    let mut t = new_test();
    add_wallet(&mut t, ISSUER);
    add_wallet(&mut t, ATTACKER);
    add_mint(&mut t, MINT);

    let ix = initialize(&mut t, ATTACKER, MINT);
    t.run(ix).fails(UNAUTHORIZED);
    let ix = initialize(&mut t, ISSUER, MINT);
    t.run(ix).succeeds();
}

#[test]
fn only_the_authority_can_allow_a_wallet() {
    let mut t = setup();
    add_wallet(&mut t, ATTACKER);
    let (wallet, token_account) = add_recipient(&mut t, MINT);

    let ix = allow(&mut t, ATTACKER, MINT, wallet);
    t.run(ix).fails(UNAUTHORIZED);
    let ix = hook(&mut t, MINT, wallet, token_account);
    t.run(ix).fails(RECIPIENT_NOT_ALLOWED);
}

#[test]
fn only_the_authority_can_disallow_a_wallet() {
    let mut t = setup();
    add_wallet(&mut t, ATTACKER);
    let (wallet, token_account) = add_recipient(&mut t, MINT);
    let ix = allow(&mut t, ISSUER, MINT, wallet);
    t.run(ix).succeeds();

    let ix = disallow(&mut t, ATTACKER, MINT, wallet);
    t.run(ix).fails(UNAUTHORIZED);
    let ix = hook(&mut t, MINT, wallet, token_account);
    t.run(ix).succeeds();
}
