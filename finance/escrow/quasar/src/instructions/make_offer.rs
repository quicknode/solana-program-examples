use {
    crate::{MakeOfferArgs, error::EscrowError, state::Offer, transfer_checked::transfer_checked},
    quasar_lang::prelude::*,
    quasar_spl::prelude::*,
};

// Token accounts and mints are `InterfaceAccount`s, not `Account`s: Quasar
// 0.2.0's IDL build cannot describe the classic layout's `COption` fields,
// so `Account<Mint>` fails `quasar build`. `Program<Token>` still limits
// every call to classic SPL Token, which refuses Token-2022 accounts.
#[derive(Accounts)]
#[data(MakeOfferArgs)]
pub struct MakeOfferAccountConstraints {
    #[account(mut)]
    pub maker: Signer,
    #[account(init(payer = maker), seeds(maker, data.id))]
    pub offer: Pda<Account<Offer>>,
    pub token_mint_a: InterfaceAccount<Mint>,
    pub token_mint_b: InterfaceAccount<Mint>,
    #[account(mut)]
    pub maker_token_account_a: InterfaceAccount<TokenAccount>,
    #[account(
        init(payer = maker, idempotent),
        token(mint = token_mint_b, authority = maker)
    )]
    pub maker_token_account_b: InterfaceAccount<TokenAccount>,
    #[account(
        init(payer = maker, idempotent),
        token(mint = token_mint_a, authority = offer)
    )]
    pub vault: InterfaceAccount<TokenAccount>,
    pub rent: Sysvar<Rent>,
    pub token_program: Program<Token>,
    pub system_program: Program<SystemProgram>,
}

/// Refuse an offer with nothing on one side. An offer of a token for a
/// different amount of itself never reaches this handler: both mint slots
/// would hold the same account, and Quasar refuses an account passed twice
/// where neither field allows it.
#[inline(always)]
pub fn handle_validate_offer(deposit: u64, receive: u64) -> Result<()> {
    require!(deposit > 0 && receive > 0, EscrowError::ZeroAmount);
    Ok(())
}

#[inline(always)]
pub fn handle_make_offer(
    accounts: &mut MakeOfferAccountConstraints,
    id: u64,
    receive: u64,
) -> Result<()> {
    let offer = Offer {
        id,
        maker: *accounts.maker.address(),
        token_mint_a: *accounts.token_mint_a.address(),
        token_mint_b: *accounts.token_mint_b.address(),
        maker_token_account_b: *accounts.maker_token_account_b.address(),
        vault: *accounts.vault.address(),
        receive,
        bump: accounts.offer.bump(),
    };
    accounts.offer.set_inner(&offer)
}

#[inline(always)]
pub fn handle_deposit_tokens(
    accounts: &mut MakeOfferAccountConstraints,
    amount: u64,
) -> Result<()> {
    let decimals = accounts.token_mint_a.decimals();
    transfer_checked(
        &accounts.token_program,
        &mut accounts.maker_token_account_a,
        &accounts.token_mint_a,
        &mut accounts.vault,
        &accounts.maker,
        amount,
        decimals,
    )
    .invoke()
}
