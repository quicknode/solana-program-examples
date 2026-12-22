use {
    quasar_external_delegate_token_master::{
        Amount, EthereumAddress, ExternalDelegateError, ID, SignedTransfer, UserAccount, UserPda,
    },
    quasar_lang::{Address, client::Instruction, wrapper::ProgramId},
    quasar_spl::token::Token,
    quasar_test::{Outcome, Test},
    solana_program_option::COption,
    solana_program_pack::Pack,
    spl_token_interface::state::{Account as TokenAccount, AccountState, Mint},
};

const MINT_DECIMALS: u8 = 6;
const MINT_AMOUNT: u64 = 1_000_000_000;
const TRANSFER_AMOUNT: u64 = 500_000_000;

/// Fixed delegate key so tests are deterministic. Any nonzero scalar below
/// the secp256k1 curve order works.
const DELEGATE_SECP256K1_PRIVATE_KEY: [u8; 32] = [0x42; 32];

// Deterministic addresses keep tests independent of discovery order.
const SYSTEM: Address = Address::new_from_array([0; 32]);
const AUTHORITY: Address = Address::new_from_array([1; 32]);
const USER_ACCOUNT: Address = Address::new_from_array([2; 32]);
const MALLORY: Address = Address::new_from_array([3; 32]);
const MINT: Address = Address::new_from_array([4; 32]);
const USER_TOKEN_ACCOUNT: Address = Address::new_from_array([5; 32]);
const RECIPIENT_TOKEN_ACCOUNT: Address = Address::new_from_array([6; 32]);
const ATTACKER: Address = Address::new_from_array([7; 32]);
const ATTACKER_TOKEN_ACCOUNT: Address = Address::new_from_array([8; 32]);

fn delegate_secret_key() -> libsecp256k1::SecretKey {
    libsecp256k1::SecretKey::parse(&DELEGATE_SECP256K1_PRIVATE_KEY).unwrap()
}

/// Ethereum address = last 20 bytes of keccak256 of the 64-byte uncompressed
/// public key (0x04 prefix dropped).
fn ethereum_address_of(secret_key: &libsecp256k1::SecretKey) -> [u8; 20] {
    let public_key = libsecp256k1::PublicKey::from_secret_key(secret_key);
    let uncompressed = public_key.serialize();
    let hash = solana_keccak_hasher::hash(&uncompressed[1..]);
    let mut address = [0u8; 20];
    address.copy_from_slice(&hash.as_ref()[12..]);
    address
}

/// Builds the exact preimage the program reconstructs onchain:
/// keccak256(program id || user account || amount LE || recipient token account || nonce LE).
fn build_transfer_authorization_message(
    user_account: &Address,
    amount: u64,
    recipient_token_account: &Address,
    nonce: u64,
) -> [u8; 32] {
    let mut preimage = Vec::new();
    preimage.extend_from_slice(ID.as_ref());
    preimage.extend_from_slice(user_account.as_ref());
    preimage.extend_from_slice(&amount.to_le_bytes());
    preimage.extend_from_slice(recipient_token_account.as_ref());
    preimage.extend_from_slice(&nonce.to_le_bytes());
    solana_keccak_hasher::hash(&preimage).to_bytes()
}

/// 65-byte recoverable signature: r || s || recovery id.
fn sign_transfer_authorization(
    secret_key: &libsecp256k1::SecretKey,
    message: &[u8; 32],
) -> [u8; 65] {
    let (signature, recovery_id) =
        libsecp256k1::sign(&libsecp256k1::Message::parse(message), secret_key);
    let mut bytes = [0u8; 65];
    bytes[..64].copy_from_slice(&signature.serialize());
    bytes[64] = recovery_id.serialize();
    bytes
}

fn user_pda() -> Address {
    UserPda::seeds(&USER_ACCOUNT).canonical(&ID).unwrap().0
}

fn tokens(test: &Test, key: &Address) -> u64 {
    TokenAccount::unpack(test.data(key))
        .expect("a token account")
        .amount
}

fn add_token_account(test: &mut Test, key: Address, owner: Address, amount: u64) {
    let mut data = vec![0; TokenAccount::LEN];
    TokenAccount {
        mint: MINT,
        owner,
        amount,
        state: AccountState::Initialized,
        ..TokenAccount::default()
    }
    .pack_into_slice(&mut data);
    let lamports = test.rent(TokenAccount::LEN);
    test.set(key, Token::ID, lamports, data);
}

fn set_ethereum_address(
    test: &mut Test,
    authority: Address,
    ethereum_address: [u8; 20],
) -> Outcome {
    test.run(
        quasar_external_delegate_token_master::set_ethereum_address::instruction(
            (USER_ACCOUNT, authority),
            EthereumAddress { ethereum_address },
        ),
    )
}

/// Fund the authority and initialize the user account. The init target enters
/// the transaction as an empty system account; the generated instruction
/// marks it as a required signer (fresh keypair account).
fn initialize_user_account() -> Test {
    let mut test = Test::new(ID, "quasar_external_delegate_token_master");
    test.add_elf(Token::ID, Test::spl_token_elf());
    test.set(AUTHORITY, SYSTEM, 10_000_000_000, vec![]);
    test.set(MALLORY, SYSTEM, 10_000_000_000, vec![]);
    test.set(USER_ACCOUNT, SYSTEM, 0, vec![]);
    test.run(
        quasar_external_delegate_token_master::initialize::instruction(
            (USER_ACCOUNT, AUTHORITY, SYSTEM),
            (),
        ),
    )
    .succeeds();
    test
}

/// Initializes the user account, links the fixed delegate Ethereum key, and
/// loads the PDA-owned token account plus an empty recipient token account.
fn setup_transfer_world() -> Test {
    let mut test = initialize_user_account();
    set_ethereum_address(
        &mut test,
        AUTHORITY,
        ethereum_address_of(&delegate_secret_key()),
    )
    .succeeds();

    // Load token state directly: a mint, the PDA-owned funded token account,
    // and the empty recipient token account.
    let mut data = vec![0; Mint::LEN];
    Mint {
        mint_authority: COption::Some(AUTHORITY),
        supply: MINT_AMOUNT,
        decimals: MINT_DECIMALS,
        is_initialized: true,
        freeze_authority: COption::None,
    }
    .pack_into_slice(&mut data);
    let lamports = test.rent(Mint::LEN);
    test.set(MINT, Token::ID, lamports, data);
    add_token_account(&mut test, USER_TOKEN_ACCOUNT, user_pda(), MINT_AMOUNT);
    add_token_account(&mut test, RECIPIENT_TOKEN_ACCOUNT, AUTHORITY, 0);
    test.set(user_pda(), SYSTEM, 0, vec![]);
    test
}

/// Transfer instruction for the Ethereum-signature path.
fn transfer_tokens_instruction(
    authority: Address,
    recipient_token_account: Address,
    amount: u64,
    signature: [u8; 65],
) -> Instruction {
    quasar_external_delegate_token_master::transfer_tokens::instruction(
        (
            USER_ACCOUNT,
            authority,
            MINT,
            USER_TOKEN_ACCOUNT,
            recipient_token_account,
            user_pda(),
            Token::ID,
        ),
        SignedTransfer { amount, signature },
    )
}

fn authority_transfer_instruction(authority: Address, amount: u64) -> Instruction {
    quasar_external_delegate_token_master::authority_transfer::instruction(
        (
            USER_ACCOUNT,
            authority,
            MINT,
            USER_TOKEN_ACCOUNT,
            RECIPIENT_TOKEN_ACCOUNT,
            user_pda(),
            Token::ID,
        ),
        Amount { amount },
    )
}

#[test]
fn initialize_creates_user_account_with_zero_state() {
    let test = initialize_user_account();

    let state = test.read::<UserAccount>(&USER_ACCOUNT);
    assert_eq!(state.authority, AUTHORITY);
    assert_eq!(state.ethereum_address, [0u8; 20]);
    assert_eq!(state.nonce, 0);
}

#[test]
fn set_ethereum_address_stores_the_address() {
    let mut test = initialize_user_account();

    let ethereum_address = ethereum_address_of(&delegate_secret_key());
    set_ethereum_address(&mut test, AUTHORITY, ethereum_address).succeeds();

    assert_eq!(
        test.read::<UserAccount>(&USER_ACCOUNT).ethereum_address,
        ethereum_address
    );
}

#[test]
fn set_ethereum_address_wrong_authority_fails() {
    let mut test = initialize_user_account();

    let result = set_ethereum_address(
        &mut test,
        MALLORY,
        ethereum_address_of(&delegate_secret_key()),
    );
    assert!(
        !result.is_ok(),
        "a signer other than user_account.authority must be rejected"
    );
}

#[test]
fn transfer_tokens_with_valid_signature_moves_tokens_and_increments_nonce() {
    let mut test = setup_transfer_world();

    let message = build_transfer_authorization_message(
        &USER_ACCOUNT,
        TRANSFER_AMOUNT,
        &RECIPIENT_TOKEN_ACCOUNT,
        0,
    );
    let signature = sign_transfer_authorization(&delegate_secret_key(), &message);

    test.run(transfer_tokens_instruction(
        AUTHORITY,
        RECIPIENT_TOKEN_ACCOUNT,
        TRANSFER_AMOUNT,
        signature,
    ))
    .succeeds();
    assert_eq!(tokens(&test, &RECIPIENT_TOKEN_ACCOUNT), TRANSFER_AMOUNT);
    assert_eq!(
        tokens(&test, &USER_TOKEN_ACCOUNT),
        MINT_AMOUNT - TRANSFER_AMOUNT
    );

    assert_eq!(test.read::<UserAccount>(&USER_ACCOUNT).nonce, 1);
}

#[test]
fn transfer_tokens_replayed_signature_fails() {
    let mut test = setup_transfer_world();

    let message = build_transfer_authorization_message(
        &USER_ACCOUNT,
        TRANSFER_AMOUNT,
        &RECIPIENT_TOKEN_ACCOUNT,
        0,
    );
    let signature = sign_transfer_authorization(&delegate_secret_key(), &message);

    let instruction = transfer_tokens_instruction(
        AUTHORITY,
        RECIPIENT_TOKEN_ACCOUNT,
        TRANSFER_AMOUNT,
        signature,
    );
    test.run(instruction.clone()).succeeds();

    // Replay the identical instruction. The stored nonce is now 1, so the
    // onchain reconstruction differs from the signed message.
    test.run(instruction)
        .fails(ExternalDelegateError::InvalidSignature);

    // Exactly one transfer happened.
    assert_eq!(tokens(&test, &RECIPIENT_TOKEN_ACCOUNT), TRANSFER_AMOUNT);
    assert_eq!(test.read::<UserAccount>(&USER_ACCOUNT).nonce, 1);
}

#[test]
fn transfer_tokens_signature_over_different_amount_fails() {
    let mut test = setup_transfer_world();

    let authorized_amount = TRANSFER_AMOUNT;
    let attempted_amount = MINT_AMOUNT;
    let message = build_transfer_authorization_message(
        &USER_ACCOUNT,
        authorized_amount,
        &RECIPIENT_TOKEN_ACCOUNT,
        0,
    );
    let signature = sign_transfer_authorization(&delegate_secret_key(), &message);

    test.run(transfer_tokens_instruction(
        AUTHORITY,
        RECIPIENT_TOKEN_ACCOUNT,
        attempted_amount,
        signature,
    ))
    .fails(ExternalDelegateError::InvalidSignature);

    assert_eq!(tokens(&test, &RECIPIENT_TOKEN_ACCOUNT), 0);
    assert_eq!(test.read::<UserAccount>(&USER_ACCOUNT).nonce, 0);
}

#[test]
fn transfer_tokens_signature_over_different_recipient_fails() {
    let mut test = setup_transfer_world();

    // Sign for the legitimate recipient, then try to redirect the transfer
    // to an attacker-controlled token account.
    add_token_account(&mut test, ATTACKER_TOKEN_ACCOUNT, ATTACKER, 0);

    let message = build_transfer_authorization_message(
        &USER_ACCOUNT,
        TRANSFER_AMOUNT,
        &RECIPIENT_TOKEN_ACCOUNT,
        0,
    );
    let signature = sign_transfer_authorization(&delegate_secret_key(), &message);

    test.run(transfer_tokens_instruction(
        AUTHORITY,
        ATTACKER_TOKEN_ACCOUNT,
        TRANSFER_AMOUNT,
        signature,
    ))
    .fails(ExternalDelegateError::InvalidSignature);

    assert_eq!(tokens(&test, &ATTACKER_TOKEN_ACCOUNT), 0);
}

#[test]
fn transfer_tokens_wrong_solana_authority_fails() {
    let mut test = setup_transfer_world();

    // A correctly signed Ethereum authorization must not bypass the
    // Solana-side authority check.
    let message = build_transfer_authorization_message(
        &USER_ACCOUNT,
        TRANSFER_AMOUNT,
        &RECIPIENT_TOKEN_ACCOUNT,
        0,
    );
    let signature = sign_transfer_authorization(&delegate_secret_key(), &message);

    let result = test.run(transfer_tokens_instruction(
        MALLORY,
        RECIPIENT_TOKEN_ACCOUNT,
        TRANSFER_AMOUNT,
        signature,
    ));
    assert!(
        !result.is_ok(),
        "a signer other than user_account.authority must be rejected"
    );
    assert_eq!(tokens(&test, &RECIPIENT_TOKEN_ACCOUNT), 0);
    assert_eq!(test.read::<UserAccount>(&USER_ACCOUNT).nonce, 0);
}

#[test]
fn authority_transfer_moves_tokens() {
    let mut test = setup_transfer_world();

    test.run(authority_transfer_instruction(AUTHORITY, TRANSFER_AMOUNT))
        .succeeds();
    assert_eq!(tokens(&test, &RECIPIENT_TOKEN_ACCOUNT), TRANSFER_AMOUNT);
    assert_eq!(
        tokens(&test, &USER_TOKEN_ACCOUNT),
        MINT_AMOUNT - TRANSFER_AMOUNT
    );
}

#[test]
fn authority_transfer_wrong_authority_fails() {
    let mut test = setup_transfer_world();

    let result = test.run(authority_transfer_instruction(MALLORY, TRANSFER_AMOUNT));
    assert!(
        !result.is_ok(),
        "a signer other than user_account.authority must be rejected"
    );
    assert_eq!(tokens(&test, &RECIPIENT_TOKEN_ACCOUNT), 0);
}
