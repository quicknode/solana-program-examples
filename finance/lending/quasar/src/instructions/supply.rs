use {
    crate::{
        constants::MINIMUM_SHARES,
        error::LendingError,
        logic::{accrue, now, snapshot_reserve},
        math::{mul_div_floor, net_total_liquidity, total_shares},
        state::Reserve,
        token_calls::transfer_checked,
    },
    quasar_lang::prelude::*,
    quasar_spl::{prelude::*, token},
};

// ---------------------------------------------------------------------------
// deposit_reserve_liquidity
// ---------------------------------------------------------------------------

#[derive(Accounts)]
pub struct DepositReserveLiquidity {
    #[account(mut)]
    pub supplier: Signer,
    #[account(
        mut,
        has_one(liquidity_mint),
        has_one(liquidity_vault),
        has_one(share_mint)
    )]
    pub reserve: Account<Reserve>,
    pub liquidity_mint: InterfaceAccount<Mint>,
    #[account(mut)]
    pub liquidity_vault: InterfaceAccount<TokenAccount>,
    #[account(mut)]
    pub share_mint: InterfaceAccount<Mint>,
    #[account(mut)]
    pub supplier_liquidity: InterfaceAccount<TokenAccount>,
    #[account(mut)]
    pub supplier_share: InterfaceAccount<TokenAccount>,
    pub token_program: Program<Token>,
}

impl DepositReserveLiquidity {
    #[inline(always)]
    pub fn run(&mut self, amount: u64) -> Result<()> {
        require!(amount > 0, LendingError::ZeroAmount);
        let (slot, timestamp) = now()?;

        let mut reserve = snapshot_reserve(&self.reserve)?;
        accrue(&mut reserve, slot, timestamp)?;

        let total = net_total_liquidity(
            reserve.available_liquidity,
            reserve.borrowed_principal,
            reserve.borrow_accumulation_factor,
            reserve.accumulated_program_fees,
        )?;
        let shares = if reserve.share_mint_supply == 0 && total == 0 {
            // Bootstrap: shares track liquidity one-for-one, less the withheld
            // minimum, so the share supply can never start at a dust amount.
            amount
                .checked_sub(MINIMUM_SHARES)
                .ok_or(LendingError::DepositTooSmall)? as u128
        } else {
            // The withheld minimum counts as shares nobody holds, here and in
            // every other conversion, so its slice of the pool is locked for
            // good. That is what stops share inflation: a lone supplier who
            // borrows from their own reserve can lift the total with the
            // interest they owe, and deposits and redemptions that round in the
            // pool's favour lift it further, until one share is worth enough to
            // round a later deposit down. With the minimum counted, their one
            // share is 1 of 1_001 and whatever they leave in the pool goes
            // mostly to shares nobody redeems.
            //
            // A reserve whose suppliers have all left takes this branch too:
            // the minimum's slice is still in the total, so the next deposit is
            // priced against it rather than bootstrapped.
            mul_div_floor(
                amount as u128,
                total_shares(reserve.share_mint_supply)?,
                total,
            )?
        };
        require!(shares > 0, LendingError::DepositTooSmall);
        let shares = u64::try_from(shares).map_err(|_| LendingError::MathOverflow)?;

        reserve.available_liquidity = reserve
            .available_liquidity
            .checked_add(amount)
            .ok_or(LendingError::MathOverflow)?;
        reserve.share_mint_supply = reserve
            .share_mint_supply
            .checked_add(shares)
            .ok_or(LendingError::MathOverflow)?;

        let decimals = reserve.liquidity_decimals;
        let seeds = Reserve::seeds(&reserve.lending_market, &reserve.liquidity_mint)
            .with_bump(reserve.bump);
        self.reserve.set_inner(&reserve)?;

        transfer_checked(
            &self.token_program,
            &mut self.supplier_liquidity,
            &self.liquidity_mint,
            &mut self.liquidity_vault,
            &self.supplier,
            amount,
            decimals,
        )
        .invoke()?;

        token::mint_to(
            &self.token_program,
            &mut self.share_mint,
            &mut self.supplier_share,
            &self.reserve,
            shares,
        )
        .invoke_signed(&seeds)
    }
}

// ---------------------------------------------------------------------------
// redeem_reserve_collateral
// ---------------------------------------------------------------------------

#[derive(Accounts)]
pub struct RedeemReserveCollateral {
    #[account(mut)]
    pub supplier: Signer,
    #[account(
        mut,
        has_one(liquidity_mint),
        has_one(liquidity_vault),
        has_one(share_mint)
    )]
    pub reserve: Account<Reserve>,
    pub liquidity_mint: InterfaceAccount<Mint>,
    #[account(mut)]
    pub liquidity_vault: InterfaceAccount<TokenAccount>,
    #[account(mut)]
    pub share_mint: InterfaceAccount<Mint>,
    #[account(mut)]
    pub supplier_liquidity: InterfaceAccount<TokenAccount>,
    #[account(mut)]
    pub supplier_share: InterfaceAccount<TokenAccount>,
    pub token_program: Program<Token>,
}

impl RedeemReserveCollateral {
    #[inline(always)]
    pub fn run(&mut self, shares: u64) -> Result<()> {
        require!(shares > 0, LendingError::ZeroAmount);
        let (slot, timestamp) = now()?;

        let mut reserve = snapshot_reserve(&self.reserve)?;
        accrue(&mut reserve, slot, timestamp)?;
        require!(
            reserve.share_mint_supply > 0,
            LendingError::InsufficientLiquidity
        );

        let total = net_total_liquidity(
            reserve.available_liquidity,
            reserve.borrowed_principal,
            reserve.borrow_accumulation_factor,
            reserve.accumulated_program_fees,
        )?;
        // The withheld minimum counts as shares nobody holds, as it does in
        // deposit_reserve_liquidity, so its slice of the pool never leaves.
        let liquidity = mul_div_floor(
            shares as u128,
            total,
            total_shares(reserve.share_mint_supply)?,
        )?;
        let liquidity = u64::try_from(liquidity).map_err(|_| LendingError::MathOverflow)?;
        require!(
            liquidity <= reserve.available_liquidity,
            LendingError::InsufficientLiquidity
        );

        reserve.available_liquidity = reserve
            .available_liquidity
            .checked_sub(liquidity)
            .ok_or(LendingError::MathOverflow)?;
        reserve.share_mint_supply = reserve
            .share_mint_supply
            .checked_sub(shares)
            .ok_or(LendingError::MathOverflow)?;

        let decimals = reserve.liquidity_decimals;
        let seeds = Reserve::seeds(&reserve.lending_market, &reserve.liquidity_mint)
            .with_bump(reserve.bump);
        self.reserve.set_inner(&reserve)?;

        token::burn(
            &self.token_program,
            &mut self.supplier_share,
            &mut self.share_mint,
            &self.supplier,
            shares,
        )
        .invoke()?;

        transfer_checked(
            &self.token_program,
            &mut self.liquidity_vault,
            &self.liquidity_mint,
            &mut self.supplier_liquidity,
            &self.reserve,
            liquidity,
            decimals,
        )
        .invoke_signed(&seeds)
    }
}
