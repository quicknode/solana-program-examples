use {
    crate::{state::Offer, transfer_checked::transfer_checked},
    quasar_lang::prelude::*,
    quasar_spl::prelude::*,
};

#[derive(Accounts)]
pub struct CancelOfferAccountConstraints {
    #[account(mut)]
    pub maker: Signer,
    // Only the maker can cancel. The mint and vault are bound to the stored
    // offer state, and the offer closes back to the maker, who paid its rent
    // in make_offer.
    #[account(
        mut,
        seeds(maker, offer.id(), bump = offer.bump()),
        has_one(maker),
        has_one(token_mint_a),
        has_one(vault),
        close(to = maker)
    )]
    pub offer: Pda<Account<Offer>>,
    pub token_mint_a: InterfaceAccount<Mint>,
    #[account(
        init(payer = maker, idempotent),
        token(mint = token_mint_a, authority = maker)
    )]
    pub maker_token_account_a: InterfaceAccount<TokenAccount>,
    #[account(mut)]
    pub vault: InterfaceAccount<TokenAccount>,
    pub rent: Sysvar<Rent>,
    pub token_program: Program<Token>,
    pub system_program: Program<SystemProgram>,
}

/// Return the vault's token A to the maker, then close the vault. Takes the
/// accounts by value: closing the vault consumes its wrapper.
#[inline(always)]
pub fn handle_withdraw_tokens_and_close_cancel_offer(
    mut accounts: CancelOfferAccountConstraints,
) -> Result<()> {
    let maker = *accounts.maker.address();
    let id = accounts.offer.id();
    let signer = Offer::seeds(&maker, &id).with_bump(accounts.offer.bump());
    let amount = accounts.vault.amount();
    let decimals = accounts.token_mint_a.decimals();
    transfer_checked(
        &accounts.token_program,
        &mut accounts.vault,
        &accounts.token_mint_a,
        &mut accounts.maker_token_account_a,
        &accounts.offer,
        amount,
        decimals,
    )
    .invoke_signed(&signer)?;
    // The transfer was built by hand, so the vault is checked again before
    // it is passed to the next call.
    accounts.vault.reload()?;

    token::close_account(
        &accounts.token_program,
        accounts.vault,
        &mut accounts.maker,
        &accounts.offer,
    )
    .invoke_signed(&signer)
}
