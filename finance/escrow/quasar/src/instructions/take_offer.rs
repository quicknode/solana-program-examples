use {
    crate::{error::EscrowError, state::Offer, transfer_checked::transfer_checked},
    quasar_lang::prelude::*,
    quasar_spl::prelude::*,
};

#[derive(Accounts)]
pub struct TakeOfferAccountConstraints {
    #[account(mut)]
    pub taker: Signer,
    // Every account the offer recorded at make time is bound to the stored
    // state: the maker, both mints, the maker's token B account, and the
    // vault. The offer closes back to the maker, who paid its rent in
    // make_offer.
    #[account(
        mut,
        seeds(maker, offer.id(), bump = offer.bump()),
        has_one(maker),
        has_one(token_mint_a),
        has_one(token_mint_b),
        has_one(maker_token_account_b),
        has_one(vault),
        check(offer.receive() > 0),
        close(to = maker)
    )]
    pub offer: Pda<Account<Offer>>,
    #[account(mut)]
    pub maker: UncheckedAccount,
    pub token_mint_a: InterfaceAccount<Mint>,
    pub token_mint_b: InterfaceAccount<Mint>,
    #[account(
        init(payer = taker, idempotent),
        token(mint = token_mint_a, authority = taker)
    )]
    pub taker_token_account_a: InterfaceAccount<TokenAccount>,
    #[account(mut)]
    pub taker_token_account_b: InterfaceAccount<TokenAccount>,
    #[account(mut)]
    pub maker_token_account_b: InterfaceAccount<TokenAccount>,
    #[account(mut)]
    pub vault: InterfaceAccount<TokenAccount>,
    pub rent: Sysvar<Rent>,
    pub token_program: Program<Token>,
    pub system_program: Program<SystemProgram>,
}

/// Refuse the take unless the offer still holds the terms the taker signed
/// for: at least `minimum_token_a_out` of token A in the vault, and no more
/// than `maximum_token_b_in` of token B wanted. Runs before any transfer.
#[inline(always)]
pub fn handle_check_offer_terms(
    accounts: &TakeOfferAccountConstraints,
    minimum_token_a_out: u64,
    maximum_token_b_in: u64,
) -> Result<()> {
    require!(
        accounts.vault.amount() >= minimum_token_a_out
            && accounts.offer.receive() <= maximum_token_b_in,
        EscrowError::OfferTermsChanged
    );
    Ok(())
}

#[inline(always)]
pub fn handle_transfer_tokens(accounts: &mut TakeOfferAccountConstraints) -> Result<()> {
    let receive = accounts.offer.receive();
    let decimals = accounts.token_mint_b.decimals();
    transfer_checked(
        &accounts.token_program,
        &mut accounts.taker_token_account_b,
        &accounts.token_mint_b,
        &mut accounts.maker_token_account_b,
        &accounts.taker,
        receive,
        decimals,
    )
    .invoke()
}

/// Pay the vault's token A to the taker, then close the vault. Takes the
/// accounts by value: closing the vault consumes its wrapper.
#[inline(always)]
pub fn handle_withdraw_tokens_and_close_take(
    mut accounts: TakeOfferAccountConstraints,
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
        &mut accounts.taker_token_account_a,
        &accounts.offer,
        amount,
        decimals,
    )
    .invoke_signed(&signer)?;
    // The transfer was built by hand, so the vault is checked again before
    // it is passed to the next call.
    accounts.vault.reload()?;

    // The maker paid the vault's rent in make_offer, so the vault closes
    // back to the maker.
    token::close_account(
        &accounts.token_program,
        accounts.vault,
        &mut accounts.maker,
        &accounts.offer,
    )
    .invoke_signed(&signer)
}
