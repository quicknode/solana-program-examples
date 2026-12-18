use anchor_lang::prelude::*;
use anchor_spl::{
    associated_token::AssociatedToken,
    token_interface::{Mint, TokenAccount, TokenInterface},
};

use crate::{
    state::Fundraiser, transfer_fee::require_no_transfer_fee, FundraiserError, MIN_AMOUNT_TO_RAISE,
};

#[derive(Accounts)]
pub struct InitializeFundraiserAccountConstraints<'info> {
    #[account(mut)]
    pub maker: Signer<'info>,

    pub mint_to_raise: InterfaceAccount<'info, Mint>,

    #[account(
        init,
        payer = maker,
        seeds = [b"fundraiser", maker.key().as_ref()],
        bump,
        space = Fundraiser::DISCRIMINATOR.len() + Fundraiser::INIT_SPACE,
    )]
    pub fundraiser: Account<'info, Fundraiser>,

    // `init_if_needed`, not `init`: the vault's address is the fundraiser PDA's
    // associated token account, and the fundraiser PDA comes only from the
    // maker's public key, so anyone can create the vault before the maker's
    // transaction lands. With `init`, that would stop this maker from ever
    // raising this mint: only this program can close the vault, and only in
    // `close_fundraiser`, which needs a fundraiser to exist. A vault created
    // that way holds no tokens or tokens someone gave away, and
    // `check_contributions` and `close_fundraiser` send its whole balance to
    // the maker.
    #[account(
        init_if_needed,
        payer = maker,
        associated_token::mint = mint_to_raise,
        associated_token::authority = fundraiser,
        associated_token::token_program = token_program,
    )]
    pub vault: InterfaceAccount<'info, TokenAccount>,

    pub system_program: Program<'info, System>,

    pub token_program: Interface<'info, TokenInterface>,

    pub associated_token_program: Program<'info, AssociatedToken>,
}

pub fn handle_initialize_fundraiser(
    accounts: &mut InitializeFundraiserAccountConstraints,
    amount: u64,
    duration: u16,
    bumps: &InitializeFundraiserAccountConstraintsBumps,
) -> Result<()> {
    // The fundraiser records the amounts contributors send, so a token that
    // keeps a fee from every transfer cannot be the token it raises.
    require_no_transfer_fee(&accounts.mint_to_raise.to_account_info())?;

    // The target must be at least MIN_AMOUNT_TO_RAISE major units, expressed
    // in minor units: MIN_AMOUNT_TO_RAISE * 10^decimals.
    let one_major_unit = 10_u64
        .checked_pow(accounts.mint_to_raise.decimals as u32)
        .ok_or(FundraiserError::MathOverflow)?;
    let minimum_amount_to_raise = MIN_AMOUNT_TO_RAISE
        .checked_mul(one_major_unit)
        .ok_or(FundraiserError::MathOverflow)?;
    require!(
        amount >= minimum_amount_to_raise,
        FundraiserError::InvalidAmount
    );

    accounts.fundraiser.set_inner(Fundraiser {
        maker: accounts.maker.key(),
        mint_to_raise: accounts.mint_to_raise.key(),
        amount_to_raise: amount,
        current_amount: 0,
        time_started: Clock::get()?.unix_timestamp,
        duration,
        claimed: false,
        open_contributions: 0,
        bump: bumps.fundraiser,
    });

    Ok(())
}
