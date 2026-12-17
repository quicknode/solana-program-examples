use {
    crate::{
        cpi::{CreateMintInstruction, MintTokensInstruction},
        MintPda,
    },
    quasar_test::prelude::*,
    spl_token::{solana_program::program_pack::Pack, state::Mint as MintState},
};

// Deterministic addresses keep tests independent of discovery order.
const PAYER: Pubkey = Pubkey::new_from_array([1; 32]);
const TOKEN_ACCOUNT: Pubkey = Pubkey::new_from_array([2; 32]);

/// Lamports that keep an account with no data rent exempt.
const RENT_MINIMUM_FOR_EMPTY_ACCOUNT: u64 = 890_880;

#[quasar_test]
fn create_mint_initializes_the_pda_mint_as_its_own_authority(test: &mut Test) {
    test.add(Wallet::new().at(PAYER));
    let mint_pda = test.derive_pda(MintPda::seeds());

    // Deliberately not 9: proves the decimals instruction argument reaches
    // the initialize_mint2 CPI instead of being hardcoded.
    let requested_decimals = 6u8;

    // The mint PDA and both programs are canonical derivations, so the
    // generated instruction only asks for the payer.
    test.send(CreateMintInstruction {
        payer: PAYER,
        decimals: requested_decimals,
    })
    .succeeds();

    // The created mint must carry the requested decimals, and be its own
    // mint authority.
    let created_mint = test.account(mint_pda).expect("mint should exist");
    let mint_state = MintState::unpack(&created_mint.data).expect("valid mint");
    assert_eq!(mint_state.decimals, requested_decimals);
    assert_eq!(mint_state.mint_authority, Some(mint_pda).into());
}

/// The mint's address is a program derived address that anyone can work out,
/// and anyone can send SOL to any address. Mallory sends the rent minimum for
/// an empty account to the mint address before the token exists. The System Program's `CreateAccount`
/// refuses an address that already holds lamports, so a `create_mint` built
/// on `CreateAccount` alone would fail for good.
#[quasar_test]
fn create_mint_succeeds_when_the_mint_address_already_holds_lamports(test: &mut Test) {
    test.add(Wallet::new().at(PAYER));
    let mint_pda = test.derive_pda(MintPda::seeds());

    // Mallory's SOL arrives at the mint address: the smallest balance an
    // address can hold, the rent minimum for an account with no data.
    test.add(
        Wallet::new()
            .at(mint_pda)
            .lamports(RENT_MINIMUM_FOR_EMPTY_ACCOUNT),
    );

    test.send(CreateMintInstruction {
        payer: PAYER,
        decimals: 9,
    })
    .succeeds();

    let created_mint = test.account(mint_pda).expect("mint should exist");
    let mint_state = MintState::unpack(&created_mint.data).expect("valid mint");
    assert_eq!(mint_state.mint_authority, Some(mint_pda).into());
    assert_eq!(created_mint.owner, spl_token::ID);
}

#[quasar_test]
fn mint_tokens_mints_with_the_pda_authority(test: &mut Test) {
    test.add(Wallet::new().at(PAYER));
    let mint_pda = test.derive_pda(MintPda::seeds());

    // The mint authority is the mint PDA itself.
    test.add(Mint::new(mint_pda).at(mint_pda).decimals(9));
    test.add(TokenAccount::new(mint_pda, PAYER).at(TOKEN_ACCOUNT));

    let amount = 1_000_000_000u64;

    // The handler mints exactly the minor-unit amount passed: no decimal
    // scaling.
    test.send(MintTokensInstruction {
        payer: PAYER,
        token_account: TOKEN_ACCOUNT,
        amount,
    })
    .succeeds()
    .has_tokens(TOKEN_ACCOUNT, amount)
    .has_supply(mint_pda, amount);
}
