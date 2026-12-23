use anchor_lang::prelude::*;
use anchor_spl::{
    associated_token::AssociatedToken,
    token_interface::{
        mint_to, transfer_checked, Mint, MintTo, TokenAccount, TokenInterface, TransferChecked,
    },
};

use crate::constants::{MINIMUM_LIQUIDITY, POOL_SEED, VAULT_SEED};
use crate::errors::PerpError;
use crate::instructions::shared::{
    liquidity_provider_aum, refresh_price_and_funding_within_band, Rounding,
};
use crate::state::Pool;

pub fn handle_add_liquidity(
    context: &mut Context<AddLiquidityAccountConstraints>,
    amount: u64,
    minimum_shares_out: u64,
) -> Result<()> {
    require!(amount > 0, PerpError::ZeroAmount);

    let pool = &mut context.accounts.pool;
    let price = refresh_price_and_funding_within_band(pool, &context.accounts.oracle_feed)?;

    let lp_supply = context.accounts.lp_mint.supply();
    let shares: u64 = if lp_supply == 0 && pool.liquidity == 0 {
        // Bootstrap: shares track collateral one-for-one, less the withheld
        // minimum, so the share supply can never start at a dust amount.
        amount
            .checked_sub(MINIMUM_LIQUIDITY)
            .ok_or(PerpError::DepositTooSmall)?
    } else {
        // shares = amount * (supply + MINIMUM_LIQUIDITY) / assets-under-management,
        // floored so the depositor never receives more than their pro-rata
        // claim. The withheld minimum counts as shares that nobody holds, here
        // and in remove_liquidity, so its slice of the pool is locked for good.
        // That lock is what stops share inflation: `liquidity` rises with
        // every funding payment and trader loss, and a provider who is also
        // the pool's only trader can pay those to themselves, so an attacker
        // holding one share could otherwise make each share expensive enough
        // to round a later deposit down and take part of it. With the minimum
        // in the divisor their one share is 1 of 1_001, and whatever they pay
        // in is spread across shares they cannot redeem.
        //
        // The same divisor covers a pool whose providers have all left: the
        // minimum's slice is still in `liquidity`, so the next deposit is
        // priced against it rather than bootstrapped.
        //
        // The pool is valued rounding up, so a fraction of a minor unit in the
        // traders' marked profit/loss raises the price of a share rather than
        // lowering it.
        let aum = liquidity_provider_aum(pool, price, Rounding::Up)?;
        require!(aum > 0, PerpError::PoolInsolvent);
        let total_shares = (lp_supply as u128)
            .checked_add(MINIMUM_LIQUIDITY as u128)
            .ok_or(PerpError::MathOverflow)?;
        (amount as u128)
            .checked_mul(total_shares)
            .ok_or(PerpError::MathOverflow)?
            .checked_div(aum as u128)
            .ok_or(PerpError::MathOverflow)?
            .try_into()
            .map_err(|_| PerpError::MathOverflow)?
    };

    require!(shares > 0, PerpError::AmountRoundsToZero);
    require!(shares >= minimum_shares_out, PerpError::SlippageExceeded);

    // Effects before interactions: record the new liquidity, then move tokens.
    pool.liquidity = pool
        .liquidity
        .checked_add(amount)
        .ok_or(PerpError::MathOverflow)?;

    transfer_checked(
        CpiContext::<_, 4>::new(
            context.accounts.token_program.address(),
            TransferChecked {
                from: context.accounts.provider_collateral.to_cpi_handle_mut(),
                mint: context.accounts.collateral_mint.to_cpi_handle(),
                to: context.accounts.custody_vault.to_cpi_handle_mut(),
                authority: context.accounts.provider.cpi_handle(),
            },
        ),
        amount,
        context.accounts.collateral_mint.decimals(),
    )?;

    // The pool signs the CPI below with its own seeds. Copy them out first: a
    // data account holds a live borrow on its buffer, which the runtime
    // rejects when the CPI borrows the same account, so the borrow is
    // released around the CPI and taken back after. Releasing commits the
    // writes above; reacquiring re-reads the account.
    let collateral_mint_key = pool.collateral_mint;
    let oracle_feed_key = pool.oracle_feed;
    let creator_key = pool.authority;
    let pool_id_bytes = pool.pool_id.to_le_bytes();
    let pool_bump = [pool.bump];
    let pool_seeds: &[&[u8]] = &[
        POOL_SEED,
        collateral_mint_key.as_ref(),
        oracle_feed_key.as_ref(),
        creator_key.as_ref(),
        &pool_id_bytes,
        &pool_bump,
    ];
    context.accounts.pool.release_borrow()?;
    mint_to(
        CpiContext::<_, 3>::new_with_signer(
            context.accounts.token_program.address(),
            MintTo {
                mint: context.accounts.lp_mint.to_cpi_handle_mut(),
                to: context.accounts.provider_lp.to_cpi_handle_mut(),
                authority: context.accounts.pool.to_cpi_handle(),
            },
            &[pool_seeds],
        ),
        shares,
    )?;
    context.accounts.pool.reacquire_borrow_mut()?;

    Ok(())
}

#[derive(Accounts)]
pub struct AddLiquidityAccountConstraints {
    #[account(mut)]
    pub provider: Signer,

    #[account(
        mut,
        seeds = [
            POOL_SEED,
            pool.collateral_mint.as_ref(),
            pool.oracle_feed.as_ref(),
            pool.authority.as_ref(),
            &pool.pool_id.to_le_bytes(),
        ],
        bump = pool.bump,
    )]
    pub pool: BorshAccount<Pool>,

    /// CHECK: validated by the `address = pool.oracle_feed` constraint below.
    #[account(address = pool.oracle_feed)]
    pub oracle_feed: UncheckedAccount,

    #[account(address = pool.collateral_mint)]
    pub collateral_mint: InterfaceAccount<Mint>,

    #[account(mut, address = pool.lp_mint)]
    pub lp_mint: InterfaceAccount<Mint>,

    #[account(
        mut,
        seeds = [VAULT_SEED, pool.address().as_ref()],
        bump,
        address = pool.custody_vault,
    )]
    pub custody_vault: InterfaceAccount<TokenAccount>,

    #[account(
        mut,
        associated_token::mint = collateral_mint,
        associated_token::authority = provider,
        associated_token::token_program = token_program,
    )]
    pub provider_collateral: InterfaceAccount<TokenAccount>,

    #[account(
        init_if_needed,
        payer = provider,
        associated_token::mint = lp_mint,
        associated_token::authority = provider,
        associated_token::token_program = token_program,
    )]
    pub provider_lp: InterfaceAccount<TokenAccount>,

    pub token_program: Interface<TokenInterface>,
    pub associated_token_program: Program<AssociatedToken>,
    pub system_program: Program<System>,
}
