#![cfg_attr(not(test), no_std)]

use quasar_lang::{cpi::Seed, prelude::*, sysvars::Sysvar};
use quasar_spl::prelude::*;

#[cfg(test)]
mod tests;

declare_id!("3LFrPHqwk5jMrmiz48BFj6NV2k4NjobgTe1jChzx3JGD");

/// SPL Mint account size in bytes.
const MINT_SPACE: usize = 82;

/// The loader that owns every upgradeable program and its `ProgramData`
/// account.
const UPGRADEABLE_LOADER_ID: Address = address!("BPFLoaderUpgradeab1e11111111111111111111111");

/// Layout of a `ProgramData` account: a 4-byte tag, the 8-byte slot of the
/// last deploy, a 1-byte flag saying whether there is an upgrade authority,
/// then the authority's 32-byte address.
const PROGRAM_DATA_TAG: [u8; 4] = [3, 0, 0, 0];
const HAS_UPGRADE_AUTHORITY_OFFSET: usize = 12;
const UPGRADE_AUTHORITY_OFFSET: usize = 13;
const UPGRADE_AUTHORITY_END: usize = UPGRADE_AUTHORITY_OFFSET + 32;

#[error_code]
pub enum TokenMinterError {
    /// `create_mint` was called by a wallet that is not the program's
    /// upgrade authority. The token is created once and its decimals cannot
    /// be changed, so only the wallet that already controls the program's
    /// code may create it.
    // 6000 is the conventional Anchor-compatible starting offset for
    // program-specific error codes.
    NotUpgradeAuthority = 6000,
}

/// Marker for the PDA at seeds = ["mint"]; used by the new
/// `address = MintPda::seeds()` form (post-PR-#195) to derive the mint PDA.
#[derive(Seeds)]
#[seeds(b"mint")]
pub struct MintPda;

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
    #[instruction(discriminator = 0)]
    pub fn create_mint(
        ctx: Ctx<CreateMintAccountConstraints>,
        decimals: u8,
    ) -> Result<(), ProgramError> {
        handle_create_mint(&mut ctx.accounts, decimals, ctx.bumps.mint)
    }

    /// Mint `amount` minor units using the PDA mint authority.
    #[instruction(discriminator = 1)]
    pub fn mint_tokens(
        ctx: Ctx<MintTokensAccountConstraints>,
        amount: u64,
    ) -> Result<(), ProgramError> {
        handle_mint_tokens(&mut ctx.accounts, amount, ctx.bumps.mint)
    }
}

/// Create the mint at a PDA. Manually created and initialized to avoid
/// a borrow conflict from `mint(authority = mint)` in the init constraint.
#[derive(Accounts)]
pub struct CreateMintAccountConstraints {
    /// Pays the rent and must be the program's upgrade authority.
    #[account(mut)]
    pub payer: Signer,
    /// This program's `ProgramData` account, which the loader keeps at the
    /// address derived from the program's address. It stores the program's
    /// upgrade authority.
    pub program_data: UncheckedAccount,
    /// The PDA that will become the mint (and its own authority).
    #[account(mut, address = MintPda::seeds())]
    pub mint: UncheckedAccount,
    pub token_program: Program<TokenProgram>,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
fn handle_create_mint(
    accounts: &mut CreateMintAccountConstraints,
    decimals: u8,
    bump: u8,
) -> Result<(), ProgramError> {
    // The token is created once, with the decimals passed here, and they
    // cannot be changed afterwards. Only the wallet that can upgrade the
    // program may create it: that wallet already controls the program's
    // code, so this trusts nobody new. Without this check the first wallet
    // to call would choose the decimals.
    let (program_data_pda, _) =
        quasar_lang::pda::try_find_program_address(&[crate::ID.as_ref()], &UPGRADEABLE_LOADER_ID)?;
    let program_data_view = accounts.program_data.to_account_view();
    if program_data_view.address() != &program_data_pda {
        return Err(ProgramError::InvalidSeeds);
    }
    if !program_data_view.owned_by(&UPGRADEABLE_LOADER_ID) {
        return Err(ProgramError::IllegalOwner);
    }
    let program_data = program_data_view.try_borrow()?;
    let payer_address = accounts.payer.to_account_view().address();
    if program_data.len() < UPGRADE_AUTHORITY_END
        || program_data[..PROGRAM_DATA_TAG.len()] != PROGRAM_DATA_TAG
        || program_data[HAS_UPGRADE_AUTHORITY_OFFSET] != 1
        || &program_data[UPGRADE_AUTHORITY_OFFSET..UPGRADE_AUTHORITY_END] != payer_address.as_ref()
    {
        return Err(TokenMinterError::NotUpgradeAuthority.into());
    }
    drop(program_data);

    let mint_address = *accounts.mint.address();
    let bump_bytes = [bump];
    let seeds: &[Seed] = &[
        Seed::from(b"mint" as &[u8]),
        Seed::from(&bump_bytes as &[u8]),
    ];

    let rent = Rent::get()?;
    let lamports = rent.minimum_balance_unchecked(MINT_SPACE);

    // Anyone can send lamports to the mint address before the mint exists,
    // and the System Program's `CreateAccount` refuses an address that holds
    // lamports. `init_account` handles both cases: `CreateAccount` for an empty
    // address, otherwise a top-up to the rent minimum, then `Allocate` and
    // `Assign`.
    let mut mint_view = accounts.mint.to_account_view().clone();
    accounts.system_program.init_account(
        &accounts.payer,
        &mut mint_view,
        lamports,
        MINT_SPACE as u64,
        accounts.token_program.address(),
        &[quasar_lang::cpi::Signer::from(seeds)],
    )?;

    accounts
        .token_program
        .initialize_mint2(&accounts.mint, decimals, &mint_address, None)
        .invoke()
}

/// Mint tokens to a token account, signing with the PDA mint authority.
#[derive(Accounts)]
pub struct MintTokensAccountConstraints {
    #[account(mut)]
    pub payer: Signer,
    /// The PDA mint whose authority is itself.
    ///
    /// Typed as `InterfaceAccount<Mint>` rather than `Account<Mint>` because
    /// newer quasar-lang requires `T: Discriminator` when combining `address =`
    /// with `Account<T>` (it reads `T::BUMP_OFFSET`). SPL `Mint` doesn't
    /// implement `Discriminator`; `InterfaceAccount` takes the generic
    /// existing-account verifier path that doesn't need it.
    #[account(mut, address = MintPda::seeds())]
    pub mint: InterfaceAccount<Mint>,
    /// Recipient token account (must already exist).
    #[account(mut)]
    pub token_account: Account<Token>,
    pub token_program: Program<TokenProgram>,
}

#[inline(always)]
fn handle_mint_tokens(
    accounts: &mut MintTokensAccountConstraints,
    amount: u64,
    mint_bump: u8,
) -> Result<(), ProgramError> {
    let bump = [mint_bump];
    let seeds: &[Seed] = &[Seed::from(b"mint" as &[u8]), Seed::from(&bump as &[u8])];

    let mint_view = accounts.mint.to_account_view().clone();
    accounts
        .token_program
        .mint_to(&mint_view, &accounts.token_account, &mint_view, amount)
        .invoke_signed(seeds)
}
