use {
    crate::{
        InitializeFundraiserArgs,
        error::FundraiserError,
        state::{Fundraiser, MIN_AMOUNT_TO_RAISE, one_major_unit},
    },
    quasar_lang::prelude::*,
    quasar_spl::prelude::*,
};

// Token accounts and mints are `InterfaceAccount`s, not `Account`s: Quasar
// 0.2.0's IDL build cannot describe the classic layout's `COption` fields,
// so `Account<Mint>` fails `quasar build`. `Program<Token>` still limits
// every call to classic SPL Token, which refuses Token-2022 accounts.
#[derive(Accounts)]
#[data(InitializeFundraiserArgs)]
pub struct InitializeFundraiserAccountConstraints {
    #[account(mut)]
    pub maker: Signer,

    pub mint_to_raise: InterfaceAccount<Mint>,

    #[account(init(payer = maker), seeds(maker))]
    pub fundraiser: Pda<Account<Fundraiser>>,

    #[account(
        init(payer = maker, idempotent),
        token(mint = mint_to_raise, authority = fundraiser)
    )]
    pub vault: InterfaceAccount<TokenAccount>,

    pub rent: Sysvar<Rent>,

    pub token_program: Program<Token>,

    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
pub fn handle_initialize_fundraiser(
    accounts: &mut InitializeFundraiserAccountConstraints,
    amount_to_raise: u64,
    duration: u16,
) -> Result<()> {
    // The target must be at least MIN_AMOUNT_TO_RAISE major units, expressed
    // in minor units: MIN_AMOUNT_TO_RAISE * 10^decimals.
    let minimum_amount_to_raise = MIN_AMOUNT_TO_RAISE
        .checked_mul(one_major_unit(accounts.mint_to_raise.decimals())?)
        .ok_or(FundraiserError::MathOverflow)?;
    require!(
        amount_to_raise >= minimum_amount_to_raise,
        FundraiserError::InvalidAmount
    );
    // A zero-day window would close before any contribution could land.
    require!(duration > 0, FundraiserError::InvalidDuration);

    let time_started = Clock::get()?.unix_timestamp;

    let fundraiser = Fundraiser {
        maker: *accounts.maker.address(),
        mint_to_raise: *accounts.mint_to_raise.address(),
        vault: *accounts.vault.address(),
        amount_to_raise,
        current_amount: 0,
        time_started,
        duration,
        claimed: false,
        open_contributions: 0,
        bump: accounts.fundraiser.bump(),
    };
    accounts.fundraiser.set_inner(&fundraiser)
}
