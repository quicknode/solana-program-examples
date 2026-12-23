use anchor_lang::prelude::*;
use anchor_spl::{
    associated_token::AssociatedToken,
    token_interface::{Mint, TokenAccount, TokenInterface},
};

use crate::constants::{MARKET_SEED, OPTION_SEED, QUOTE_VAULT_SEED, UNDERLYING_VAULT_SEED};
use crate::contract_math;
use crate::errors::OptionsError;
use crate::instructions::shared::{check_custody, transfer_from_vault};
use crate::state::{Market, OptionContract, OptionKind, OptionStatus};

/// The holder let the option expire, so the writer takes the collateral
/// back. The premium was the writer's the moment it was paid; this is the
/// other half of a writer's return. The option closes.
pub fn handle_reclaim_collateral(
    context: Context<ReclaimCollateralAccountConstraints>,
) -> Result<()> {
    let option = &context.accounts.option;
    require!(
        option.status == OptionStatus::Held,
        OptionsError::OptionNotHeld
    );
    // The writer may reclaim once now >= expiry: the complement of the
    // holder's window, so the two can never both claim the collateral.
    let now = Clock::get()?.unix_timestamp;
    require!(
        contract_math::may_reclaim(now, option.expiry),
        OptionsError::OptionNotExpired
    );

    let kind = option.kind;
    let collateral =
        contract_math::collateral_amount(kind, option.underlying_amount, option.strike_amount);

    let market = &mut context.accounts.market;
    let mut underlying_after = context.accounts.underlying_vault.amount;
    let mut quote_after = context.accounts.quote_vault.amount;
    match kind {
        OptionKind::Call => {
            market.underlying_owed = market
                .underlying_owed
                .checked_sub(collateral)
                .ok_or(OptionsError::MathOverflow)?;
            underlying_after = underlying_after
                .checked_sub(collateral)
                .ok_or(OptionsError::CustodyInvariantViolated)?;
        }
        OptionKind::Put => {
            market.quote_owed = market
                .quote_owed
                .checked_sub(collateral)
                .ok_or(OptionsError::MathOverflow)?;
            quote_after = quote_after
                .checked_sub(collateral)
                .ok_or(OptionsError::CustodyInvariantViolated)?;
        }
    }
    check_custody(market, underlying_after, quote_after)?;

    match kind {
        OptionKind::Call => transfer_from_vault(
            &context.accounts.token_program,
            &mut context.accounts.underlying_vault,
            &context.accounts.underlying_mint,
            &mut context.accounts.writer_underlying,
            market,
            collateral,
        ),
        OptionKind::Put => transfer_from_vault(
            &context.accounts.token_program,
            &mut context.accounts.quote_vault,
            &context.accounts.quote_mint,
            &mut context.accounts.writer_quote,
            market,
            collateral,
        ),
    }
    // The option closes to the writer through `close = writer`.
}

#[derive(Accounts)]
pub struct ReclaimCollateralAccountConstraints<'info> {
    #[account(mut, address = option.writer)]
    pub writer: Signer<'info>,

    #[account(
        mut,
        seeds = [MARKET_SEED, market.underlying_mint.as_ref(), market.quote_mint.as_ref(), market.admin.as_ref(), market.market_id.to_le_bytes().as_ref()],
        bump = market.bump,
        address = option.market,
    )]
    pub market: Box<Account<'info, Market>>,

    #[account(
        mut,
        close = writer,
        seeds = [OPTION_SEED, market.key().as_ref(), writer.key().as_ref(), option.id.to_le_bytes().as_ref()],
        bump = option.bump,
    )]
    pub option: Box<Account<'info, OptionContract>>,

    #[account(address = market.underlying_mint)]
    pub underlying_mint: Box<InterfaceAccount<'info, Mint>>,

    #[account(address = market.quote_mint)]
    pub quote_mint: Box<InterfaceAccount<'info, Mint>>,

    #[account(
        mut,
        seeds = [UNDERLYING_VAULT_SEED, market.key().as_ref()],
        bump,
        address = market.underlying_vault,
    )]
    pub underlying_vault: Box<InterfaceAccount<'info, TokenAccount>>,

    #[account(
        mut,
        seeds = [QUOTE_VAULT_SEED, market.key().as_ref()],
        bump,
        address = market.quote_vault,
    )]
    pub quote_vault: Box<InterfaceAccount<'info, TokenAccount>>,

    // A call writer's collateral comes back here. A put writer may never have
    // held the underlying (or may have closed the account since writing), so
    // it is created if needed, at the writer's expense, as `collect_proceeds`
    // does.
    #[account(
        init_if_needed,
        payer = writer,
        associated_token::mint = underlying_mint,
        associated_token::authority = writer,
        associated_token::token_program = token_program,
    )]
    pub writer_underlying: Box<InterfaceAccount<'info, TokenAccount>>,

    #[account(
        mut,
        associated_token::mint = quote_mint,
        associated_token::authority = writer,
        associated_token::token_program = token_program,
    )]
    pub writer_quote: Box<InterfaceAccount<'info, TokenAccount>>,

    pub token_program: Interface<'info, TokenInterface>,
    pub associated_token_program: Program<'info, AssociatedToken>,
    pub system_program: Program<'info, System>,
}
