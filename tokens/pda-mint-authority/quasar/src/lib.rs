#![no_std]

use quasar_lang::{
    cpi::{Cpi, CpiAccount},
    prelude::*,
    sysvar::RentSource,
    wrapper::ProgramId,
};
use quasar_spl::prelude::*;

declare_id!("3LFrPHqwk5jMrmiz48BFj6NV2k4NjobgTe1jChzx3JGD");

/// SPL Mint account size in bytes.
const MINT_SPACE: usize = 82;

/// SPL Token instruction tags.
const MINT_TO: u8 = 7;
const INITIALIZE_MINT_2: u8 = 20;

/// The PDA at seeds = ["mint"]: the mint's address, and its own mint
/// authority.
#[derive(Seeds)]
#[seeds(b"mint")]
pub struct MintPda;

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

/// Demonstrates using a PDA as the mint authority for an SPL token.
///
/// The mint account is created at the PDA address derived from `["mint"]`.
/// The same PDA serves as both the mint address AND the mint authority,
/// so minting requires PDA signing.
#[program]
mod quasar_pda_mint_authority {
    use super::*;

    /// Create a token mint at a PDA with the caller-supplied number of
    /// decimals. The PDA is its own mint authority.
    #[instruction(0)]
    pub fn create_mint(mut ctx: Ctx<CreateMintAccountConstraints, Decimals>) -> Result<()> {
        let decimals = ctx.data.decimals;
        handle_create_mint(&mut ctx.accounts, decimals)
    }

    /// Mint `amount` minor units using the PDA mint authority.
    #[instruction(1)]
    pub fn mint_tokens(mut ctx: Ctx<MintTokensAccountConstraints, Amount>) -> Result<()> {
        let amount = ctx.data.amount;
        handle_mint_tokens(&mut ctx.accounts, amount)
    }
}

/// Create the mint at a PDA. Manually created and initialized: the
/// `mint(authority = ..)` init constraint takes another field as the
/// authority, and here the mint is its own.
#[derive(Accounts)]
pub struct CreateMintAccountConstraints {
    #[account(mut)]
    pub payer: Signer,
    /// The PDA that will become the mint (and its own authority).
    #[account(mut, seeds())]
    pub mint: Pda<UncheckedAccount, MintPda>,
    pub token_program: Program<Token>,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
fn handle_create_mint(accounts: &mut CreateMintAccountConstraints, decimals: u8) -> Result<()> {
    let mint_address = *accounts.mint.address();
    let signer = MintPda::seeds().with_bump(accounts.mint.bump());

    // Anyone can send lamports to the mint address before the mint exists,
    // and the System Program's `CreateAccount` refuses an address that holds
    // lamports. `system::create` handles both cases: `CreateAccount` for an
    // empty address, otherwise a top-up to the rent minimum, then `Allocate`
    // and `Assign`.
    quasar_lang::system::create(
        &accounts.system_program,
        &accounts.payer,
        &mut accounts.mint,
        MINT_SPACE,
        &Token::ID,
        Some(&signer),
        &RentSource::new(None),
    )?;

    // Quasar 0.2.0's quasar-spl has no public `initialize_mint2` helper, so
    // the call is built by hand: the tag, the decimals, the mint authority
    // (the mint itself), then `COption::None` (one zero byte) for the freeze
    // authority.
    let mut data = [0u8; 35];
    data[0] = INITIALIZE_MINT_2;
    data[1] = decimals;
    data[2..34].copy_from_slice(mint_address.as_ref());

    Cpi::new(
        &accounts.token_program,
        [CpiAccount::writable(&mut accounts.mint)],
        data,
    )
    .invoke()
}

/// Mint tokens to a token account, signing with the PDA mint authority.
// Token accounts and mints are `InterfaceAccount`s, not `Account`s: Quasar
// 0.2.0's IDL build cannot describe the classic layout's `COption` fields,
// so `Account<Mint>` fails `quasar build`. `Program<Token>` still limits
// every call to classic SPL Token, which refuses Token-2022 accounts.
#[derive(Accounts)]
pub struct MintTokensAccountConstraints {
    #[account(mut)]
    pub payer: Signer,
    /// The PDA mint whose authority is itself.
    #[account(mut, seeds())]
    pub mint: Pda<InterfaceAccount<Mint>, MintPda>,
    /// Recipient token account (must already exist).
    #[account(mut)]
    pub token_account: InterfaceAccount<TokenAccount>,
    pub token_program: Program<Token>,
}

#[inline(always)]
fn handle_mint_tokens(accounts: &mut MintTokensAccountConstraints, amount: u64) -> Result<()> {
    let signer = MintPda::seeds().with_bump(accounts.mint.bump());

    let mut data = [MINT_TO; 9];
    data[1..].copy_from_slice(&amount.to_le_bytes());

    // `token::mint_to` takes the mint by `&mut` and the authority by `&`,
    // so it cannot take one account as both. Quasar 0.2.0 has no safe way to
    // pass one account twice to a call: `CpiAccount::writable` needs the
    // only borrow of the wrapper. `CpiAccount::paying` takes it by `&` and
    // passes it writable and signing, beside a second, read-only signing
    // entry for the authority role.
    // SAFETY: `paying` asks that the call change only lamports; `MintTo`
    // also changes the mint's supply, in its data. That data is never
    // borrowed across the call: the handler holds no reference into it, and
    // neither the handler nor anything after it reads the mint again. The
    // call leaves it a valid mint of the Token program, so its checks hold.
    let mint = unsafe { CpiAccount::paying(&*accounts.mint) };
    Cpi::new(
        &accounts.token_program,
        [
            mint,
            CpiAccount::writable(&mut accounts.token_account),
            CpiAccount::readonly(&*accounts.mint).signer(),
        ],
        data,
    )
    .invoke_signed(&signer)
}
