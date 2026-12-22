#![no_std]

use quasar_lang::{
    cpi::{Cpi, CpiAccount},
    pda::Seeds,
    prelude::*,
    sysvar::RentSource,
    wrapper::ProgramId,
};
use quasar_spl::prelude::*;

declare_id!("3LFrPHqwk5jMrmiz48BFj6NV2k4NjobgTe1jChzx3JGD");

/// SPL Mint account size in bytes.
const MINT_SPACE: usize = 82;

/// SPL Token instruction tag for `InitializeMint2`.
const INITIALIZE_MINT_2: u8 = 20;

/// The loader that owns every upgradeable program and its `ProgramData`
/// account.
const UPGRADEABLE_LOADER_ID: Address =
    Address::from_str_const("BPFLoaderUpgradeab1e11111111111111111111111");

/// Layout of a `ProgramData` account: a 4-byte tag, the 8-byte slot of the
/// last deploy, a 1-byte flag saying whether there is an upgrade authority,
/// then the authority's 32-byte address.
const PROGRAM_DATA_TAG: [u8; 4] = [3, 0, 0, 0];
const HAS_UPGRADE_AUTHORITY_OFFSET: usize = 12;
const UPGRADE_AUTHORITY_OFFSET: usize = 13;
const UPGRADE_AUTHORITY_END: usize = UPGRADE_AUTHORITY_OFFSET + 32;

// Quasar 0.2's #[error_code] numbers variants from 6000, the conventional
// Anchor-compatible offset, so `NotUpgradeAuthority` is 6000.
#[error_code]
pub enum TokenMinterError {
    /// `create_mint` was called by a wallet that is not the program's
    /// upgrade authority. The token is created once and its decimals cannot
    /// be changed, so only the wallet that already controls the program's
    /// code may create it.
    NotUpgradeAuthority,
}

/// The PDA at seeds = ["mint"]: the mint's address.
#[derive(Seeds)]
#[seeds(b"mint")]
pub struct MintPda;

/// The PDA at seeds = ["mint_authority"]: the mint's mint authority. Only
/// this program can sign for it, so only this program can mint.
///
/// The Anchor versions of this example use the mint's own PDA as its
/// authority. Quasar 0.2.0 cannot express that: minting would pass the mint
/// to the Token program twice, once writable (its supply changes) and once as
/// the signing authority, and 0.2.0 has no safe way to pass one account in two
/// roles of one call. See the README's "Why a separate mint authority".
#[derive(Seeds)]
#[seeds(b"mint_authority")]
pub struct MintAuthorityPda;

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
/// The mint account is created at the PDA derived from `["mint"]`, and its
/// mint authority is the PDA derived from `["mint_authority"]`, so minting
/// requires the program to sign for that PDA.
#[program]
mod quasar_pda_mint_authority {
    use super::*;

    /// Create a token mint at a PDA with the caller-supplied number of
    /// decimals, with the mint authority PDA as its mint authority.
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

/// Create the mint at a PDA. Created and initialized by hand: Quasar 0.2.0's
/// `init(..), mint(..)` constraint cannot take `seeds`, so it cannot create a
/// mint at a PDA.
#[derive(Accounts)]
pub struct CreateMintAccountConstraints {
    /// Pays the rent and must be the program's upgrade authority.
    #[account(mut)]
    pub payer: Signer,
    /// This program's `ProgramData` account, which the loader keeps at the
    /// address derived from the program's address. It stores the program's
    /// upgrade authority.
    pub program_data: UncheckedAccount,
    /// The PDA that will become the mint.
    #[account(mut, seeds())]
    pub mint: Pda<UncheckedAccount, MintPda>,
    /// The PDA that becomes the mint's authority. It holds no data; passing
    /// it lets Quasar check that it is the canonical PDA.
    #[account(seeds())]
    pub mint_authority: Pda<UncheckedAccount, MintAuthorityPda>,
    pub token_program: Program<Token>,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
fn handle_create_mint(accounts: &mut CreateMintAccountConstraints, decimals: u8) -> Result<()> {
    // The token is created once, with the decimals passed here, and they
    // cannot be changed afterwards. Only the wallet that can upgrade the
    // program may create it: that wallet already controls the program's
    // code, so this trusts nobody new. Without this check the first wallet
    // to call would choose the decimals.
    let (program_data_pda, _) =
        Seeds::new([crate::ID.as_ref()]).canonical(&UPGRADEABLE_LOADER_ID)?;
    if accounts.program_data.address() != &program_data_pda {
        return Err(ProgramError::InvalidSeeds);
    }
    if accounts.program_data.owner() != &UPGRADEABLE_LOADER_ID {
        return Err(ProgramError::IllegalOwner);
    }
    let program_data = accounts.program_data.data();
    let payer_address = accounts.payer.address();
    if program_data.len() < UPGRADE_AUTHORITY_END
        || program_data[..PROGRAM_DATA_TAG.len()] != PROGRAM_DATA_TAG
        || program_data[HAS_UPGRADE_AUTHORITY_OFFSET] != 1
        || &program_data[UPGRADE_AUTHORITY_OFFSET..UPGRADE_AUTHORITY_END] != payer_address.as_ref()
    {
        return Err(TokenMinterError::NotUpgradeAuthority.into());
    }

    let mint_authority = *accounts.mint_authority.address();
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
    // PDA, then `COption::None` (one zero byte) for the freeze authority.
    let mut data = [0u8; 35];
    data[0] = INITIALIZE_MINT_2;
    data[1] = decimals;
    data[2..34].copy_from_slice(mint_authority.as_ref());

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
    /// The PDA mint.
    #[account(mut, seeds())]
    pub mint: Pda<InterfaceAccount<Mint>, MintPda>,
    /// The PDA that is the mint's authority. The Token program checks that
    /// it is the mint's authority and that it signed.
    #[account(seeds())]
    pub mint_authority: Pda<UncheckedAccount, MintAuthorityPda>,
    /// Recipient token account (must already exist).
    #[account(mut)]
    pub token_account: InterfaceAccount<TokenAccount>,
    pub token_program: Program<Token>,
}

#[inline(always)]
fn handle_mint_tokens(accounts: &mut MintTokensAccountConstraints, amount: u64) -> Result<()> {
    let signer = MintAuthorityPda::seeds().with_bump(accounts.mint_authority.bump());
    token::mint_to(
        &accounts.token_program,
        &mut accounts.mint,
        &mut accounts.token_account,
        &accounts.mint_authority,
        amount,
    )
    .invoke_signed(&signer)
}
