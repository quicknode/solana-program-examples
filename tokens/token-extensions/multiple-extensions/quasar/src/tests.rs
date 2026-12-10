use {crate::cpi::InitializeInstruction, quasar_test::prelude::*};

// Deterministic addresses keep tests independent of discovery order.
const PAYER: Pubkey = Pubkey::new_from_array([1; 32]);
const MINT: Pubkey = Pubkey::new_from_array([2; 32]);

/// Initialize creates a Token-2022 mint with the MintCloseAuthority and
/// NonTransferable extensions.
#[quasar_test]
fn initialize_creates_a_mint_with_multiple_extensions(test: &mut Test) {
    test.add(Wallet::new().at(PAYER));
    // The mint enters the transaction as an empty system account; the program
    // creates and initializes it via CPI.

    test.send(InitializeInstruction {
        payer: PAYER,
        mint_account: MINT,
    })
    .succeeds();

    let mint = test.account(MINT).expect("mint account exists");
    assert_eq!(mint.owner, SPL_TOKEN_2022_PROGRAM_ID);
    // 165 base + 1 account-type byte + (4 TLV header + 32) MintCloseAuthority
    // + (4 TLV header + 0) NonTransferable = 206 bytes.
    assert_eq!(mint.data.len(), 206);

    // Extensions are laid out as type (u16), length (u16), value, in the order
    // they were initialized. MintCloseAuthority is extension type 3 and holds
    // the close authority's address.
    let extensions = &mint.data[166..];
    assert_eq!(u16::from_le_bytes([extensions[0], extensions[1]]), 3);
    assert_eq!(u16::from_le_bytes([extensions[2], extensions[3]]), 32);
    assert_eq!(&extensions[4..36], PAYER.as_ref());
    // NonTransferable is extension type 9, with no data.
    assert_eq!(u16::from_le_bytes([extensions[36], extensions[37]]), 9);
    assert_eq!(u16::from_le_bytes([extensions[38], extensions[39]]), 0);
}
