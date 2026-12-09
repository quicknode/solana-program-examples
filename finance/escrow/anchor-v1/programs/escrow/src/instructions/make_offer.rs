use anchor_lang::prelude::*;

use anchor_spl::{
    associated_token::AssociatedToken,
    token_interface::{Mint, TokenAccount, TokenInterface},
};

use crate::{error::EscrowError, Offer};

use super::transfer_tokens;

// See https://www.anchor-lang.com/docs/references/account-constraints#instruction-attribute
#[derive(Accounts)]
#[instruction(id: u64)]
pub struct MakeOfferAccountConstraints<'info> {
    #[account(mut)]
    pub maker: Signer<'info>,

    #[account(mint::token_program = token_program)]
    pub token_mint_a: InterfaceAccount<'info, Mint>,

    #[account(mint::token_program = token_program)]
    pub token_mint_b: InterfaceAccount<'info, Mint>,

    #[account(
        mut,
        associated_token::mint = token_mint_a,
        associated_token::authority = maker,
        associated_token::token_program = token_program
    )]
    pub maker_token_account_a: InterfaceAccount<'info, TokenAccount>,

    // The maker's token-B ATA is initialized here, paid by the maker, so the
    // rent burden lives with the party who chose to open the offer (take_offer
    // requires this account to already exist).
    #[account(
        init_if_needed,
        payer = maker,
        associated_token::mint = token_mint_b,
        associated_token::authority = maker,
        associated_token::token_program = token_program
    )]
    pub maker_token_account_b: InterfaceAccount<'info, TokenAccount>,

    #[account(
        init,
        payer = maker,
        space = Offer::DISCRIMINATOR.len() + Offer::INIT_SPACE,
        seeds = [b"offer", maker.key().as_ref(), id.to_le_bytes().as_ref()],
        bump
    )]
    pub offer: Account<'info, Offer>,

    // `init_if_needed`, not `init`: the vault's address is the offer PDA's ATA, so
    // anyone can work it out and create that ATA before the maker's transaction
    // lands. With `init`, that would make every `make_offer` for this maker and
    // id fail, for good: only this program can close the vault, and it closes it
    // only when an offer is taken or cancelled. An ATA created that way is empty
    // or holds tokens someone gave away, so the offer is backed either way.
    #[account(
        init_if_needed,
        payer = maker,
        associated_token::mint = token_mint_a,
        associated_token::authority = offer,
        associated_token::token_program = token_program
    )]
    pub vault: InterfaceAccount<'info, TokenAccount>,

    pub associated_token_program: Program<'info, AssociatedToken>,
    pub token_program: Interface<'info, TokenInterface>,
    pub system_program: Program<'info, System>,
}

// Refuse an offer with nothing on one side. An offer of a token for a
// different amount of itself never reaches this handler: the maker's token-A
// and token-B accounts would be the same account, and Anchor refuses the same
// mutable account twice with `ConstraintDuplicateMutableAccount`.
pub fn handle_validate_offer(
    token_a_offered_amount: u64,
    token_b_wanted_amount: u64,
) -> Result<()> {
    require!(
        token_a_offered_amount > 0 && token_b_wanted_amount > 0,
        EscrowError::ZeroAmount
    );
    Ok(())
}

// Move the tokens from the maker's ATA to the vault
pub fn handle_send_offered_tokens_to_vault(
    context: &Context<MakeOfferAccountConstraints>,
    token_a_offered_amount: u64,
) -> Result<()> {
    transfer_tokens(
        &context.accounts.maker_token_account_a,
        &context.accounts.vault,
        &token_a_offered_amount,
        &context.accounts.token_mint_a,
        &context.accounts.maker.to_account_info(),
        &context.accounts.token_program,
        None,
    )
}

// Save the details of the offer to the offer account
pub fn handle_save_offer(
    context: Context<MakeOfferAccountConstraints>,
    id: u64,
    token_b_wanted_amount: u64,
) -> Result<()> {
    context.accounts.offer.set_inner(Offer {
        id,
        maker: context.accounts.maker.key(),
        token_mint_a: context.accounts.token_mint_a.key(),
        token_mint_b: context.accounts.token_mint_b.key(),
        token_b_wanted_amount,
        bump: context.bumps.offer,
    });
    Ok(())
}
