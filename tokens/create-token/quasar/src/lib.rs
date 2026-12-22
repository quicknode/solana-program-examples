#![no_std]

use quasar_lang::{
    cpi::{Cpi, CpiAccount},
    pda::SignerSeeds,
    prelude::*,
    sysvar::RentSource,
    wrapper::ProgramId,
};
use quasar_spl::prelude::*;

declare_id!("GwvQ53QTu1xz3XXYfG5m5jEqwhMBvVBudPS8TUuFYnhT");

/// SPL Mint account size in bytes.
const MINT_SPACE: usize = 82;

/// SPL Token `InitializeMint2` instruction tag.
const INITIALIZE_MINT_2: u8 = 20;

/// The number of decimals for the new mint.
#[derive(InstructionData)]
pub struct Decimals {
    pub decimals: u8,
}

/// How many minor units (the raw integer the token program operates on) to
/// mint. No scaling happens onchain.
#[derive(InstructionData)]
pub struct Amount {
    pub amount: u64,
}

/// Creates a token mint and mints initial tokens to the creator's token account.
///
/// The Anchor version uses Metaplex for onchain metadata. Quasar's metadata
/// crate is demonstrated in the `nft-operations` example; this example focuses
/// on the core SPL Token operations: creating a mint and minting tokens.
#[program]
mod quasar_create_token {
    use super::*;

    /// Create a new token mint with the caller-supplied number of decimals.
    #[instruction(0)]
    pub fn create_token(mut ctx: Ctx<CreateTokenAccountConstraints, Decimals>) -> Result<()> {
        let decimals = ctx.data.decimals;
        handle_create_token(&mut ctx.accounts, decimals)
    }

    /// Mint `amount` minor units to the creator's token account.
    #[instruction(1)]
    pub fn mint_tokens(mut ctx: Ctx<MintTokensAccountConstraints, Amount>) -> Result<()> {
        let amount = ctx.data.amount;
        handle_mint_tokens(&mut ctx.accounts, amount)
    }
}

/// Accounts for creating a new token mint.
///
/// The mint is created and initialized in the handler (create_account +
/// initialize_mint2 CPIs) rather than through Quasar's `mint(...)` init
/// constraint, so the mint keeps its `UncheckedAccount` type and the
/// accounts the instruction takes stay the same.
#[derive(Accounts)]
pub struct CreateTokenAccountConstraints {
    #[account(mut)]
    pub payer: Signer,
    /// The new mint. Must sign (it is a fresh keypair account).
    #[account(mut)]
    pub mint: UncheckedAccount,
    pub token_program: Program<Token>,
    pub system_program: Program<SystemProgram>,
}

/// Accounts for minting tokens to an existing token account.
// Token accounts and mints are `InterfaceAccount`s, not `Account`s: Quasar
// 0.2.0's IDL build cannot describe the classic layout's `COption` fields,
// so `Account<Mint>` fails `quasar build`. `Program<Token>` still limits
// every call to classic SPL Token, which refuses Token-2022 accounts.
#[derive(Accounts)]
pub struct MintTokensAccountConstraints {
    #[account(mut)]
    pub authority: Signer,
    #[account(mut)]
    pub mint: InterfaceAccount<Mint>,
    #[account(mut)]
    pub token_account: InterfaceAccount<TokenAccount>,
    pub token_program: Program<Token>,
}

#[inline(always)]
fn handle_create_token(accounts: &mut CreateTokenAccountConstraints, decimals: u8) -> Result<()> {
    quasar_lang::system::create(
        &accounts.system_program,
        &accounts.payer,
        &mut accounts.mint,
        MINT_SPACE,
        &Token::ID,
        None::<&SignerSeeds<'_, 0>>,
        &RentSource::new(None),
    )?;

    // Quasar 0.2.0's quasar-spl has no public `initialize_mint2` helper, so
    // the call is built by hand: the tag, the decimals, the mint authority,
    // then `COption::None` (one zero byte) for the freeze authority.
    let mut data = [0u8; 35];
    data[0] = INITIALIZE_MINT_2;
    data[1] = decimals;
    data[2..34].copy_from_slice(accounts.payer.address().as_ref());

    Cpi::new(
        &accounts.token_program,
        [CpiAccount::writable(&mut accounts.mint)],
        data,
    )
    .invoke()
}

#[inline(always)]
fn handle_mint_tokens(accounts: &mut MintTokensAccountConstraints, amount: u64) -> Result<()> {
    token::mint_to(
        &accounts.token_program,
        &mut accounts.mint,
        &mut accounts.token_account,
        &accounts.authority,
        amount,
    )
    .invoke()
}
