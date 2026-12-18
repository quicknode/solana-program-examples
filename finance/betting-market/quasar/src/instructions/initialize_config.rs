use quasar_lang::prelude::*;
use quasar_spl::prelude::*;

use crate::errors::BettingError;
use crate::state::Config;

pub const MAX_FEE_BPS: u16 = 10_000;

// The mint is an `InterfaceAccount`, not an `Account`: Quasar 0.2.0's IDL
// build cannot describe the classic layout's `COption` fields, so
// `Account<Mint>` fails `quasar build`. `Program<Token>` still limits every
// call to classic SPL Token, which refuses Token-2022 accounts.
#[derive(Accounts)]
pub struct InitializeConfigAccountConstraints {
    #[account(mut)]
    pub admin: Signer,

    pub token_mint: InterfaceAccount<Mint>,

    #[account(init(payer = admin), seeds())]
    pub config: Pda<Account<Config>>,

    pub rent: Sysvar<Rent>,
    pub token_program: Program<Token>,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
pub fn handle_initialize_config(
    accounts: &mut InitializeConfigAccountConstraints,
    default_fee_bps: u16,
    fee_recipient: Address,
) -> Result<()> {
    require!(default_fee_bps <= MAX_FEE_BPS, BettingError::FeeTooHigh);

    let config = Config {
        admin: *accounts.admin.address(),
        token_mint: *accounts.token_mint.address(),
        fee_recipient,
        default_fee_bps,
        event_count: 0,
        bump: accounts.config.bump(),
    };
    accounts.config.set_inner(&config)
}
