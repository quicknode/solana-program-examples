use quasar_lang::{prelude::*, system, sysvar::RentSource, wrapper::ProgramId};
use quasar_spl::prelude::*;

use crate::state::{AssetRate, RouterConfig, TreasuryPda};
use crate::token_calls::{TOKEN_ACCOUNT_LEN, initialize_account3};

#[derive(Accounts)]
pub struct SetRateAccountConstraints {
    #[account(mut)]
    pub authority: Signer,

    #[account(seeds(bump = router_config.bump()), has_one(authority))]
    pub router_config: Pda<Account<RouterConfig>>,

    pub asset_mint: InterfaceAccount<Mint>,
    pub usdc_mint: InterfaceAccount<Mint>,

    #[account(init(payer = authority, idempotent), seeds(asset_mint))]
    pub asset_rate: Pda<Account<AssetRate>>,

    // The USDC treasury, owned by the router config account. Quasar 0.2.0's
    // `init(..), token(..)` takes no `seeds`, so `seeds()` only checks the
    // address here, and the handler creates the treasury on the first call
    // and checks it on later ones.
    #[account(mut, seeds())]
    pub router_usdc_treasury: Pda<UncheckedAccount, TreasuryPda>,

    pub rent: Sysvar<Rent>,
    pub token_program: Program<Token>,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
pub fn handle_set_rate(
    accounts: &mut SetRateAccountConstraints,
    usdc_per_token: u64,
) -> Result<()> {
    let bump = accounts.asset_rate.bump();
    accounts.asset_rate.set_inner(&AssetRate {
        mint: *accounts.asset_mint.address(),
        usdc_per_token,
        bump,
    })?;

    let router_config = *accounts.router_config.address();
    let usdc_mint = *accounts.usdc_mint.address();
    let treasury = &mut accounts.router_usdc_treasury;
    if *treasury.owner() == Token::ID && treasury.data().len() == TOKEN_ACCOUNT_LEN {
        // The treasury already exists. As `init(idempotent), token(..)` would,
        // check that it holds USDC and belongs to the router config. A token
        // account starts with its mint, then its owner.
        let data = treasury.data();
        if data[..32] != *usdc_mint.as_ref() {
            return Err(quasar_spl::token::Error::Mint.into());
        }
        if data[32..64] != *router_config.as_ref() {
            return Err(quasar_spl::token::Error::Authority.into());
        }
        return Ok(());
    }

    let signer = TreasuryPda::seeds().with_bump(treasury.bump());
    system::create(
        &accounts.system_program,
        &accounts.authority,
        treasury,
        TOKEN_ACCOUNT_LEN,
        &Token::ID,
        Some(&signer),
        &RentSource::new(Some(accounts.rent.entry())),
    )?;
    initialize_account3(
        &accounts.token_program,
        treasury,
        &accounts.usdc_mint,
        &router_config,
    )
    .invoke()
}
