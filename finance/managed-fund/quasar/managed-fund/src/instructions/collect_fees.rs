use quasar_lang::prelude::*;
use quasar_spl::prelude::*;

use crate::errors::FundError;
use crate::state::{Fund, ShareMintPda};

const SECONDS_PER_YEAR: u64 = 31_536_000;

#[derive(Accounts)]
pub struct CollectFeesAccountConstraints {
    /// Read-only: the manager is stored on the fund; fees are minted to
    /// their share account. Not a signer - anyone may trigger accrual.
    pub manager: UncheckedAccount,

    #[account(mut, seeds(fund.index(), bump = fund.bump()), has_one(manager))]
    pub fund: Pda<Account<Fund>>,

    #[account(mut, seeds(fund))]
    pub share_mint: Pda<InterfaceAccount<Mint>, ShareMintPda>,

    /// The manager's share token account - receives fee shares.
    #[account(mut)]
    pub manager_share_account: InterfaceAccount<TokenAccount>,

    #[account(mut)]
    pub payer: Signer,

    pub token_program: Program<Token>,
}

#[inline(always)]
pub fn handle_collect_fees(accounts: &mut CollectFeesAccountConstraints) -> Result<()> {
    // `(*account).owner()` is the token account's owner field;
    // `account.owner()` would be the Token program that owns the account.
    require!(
        (*accounts.manager_share_account).owner() == accounts.fund.manager(),
        FundError::InvalidRecipient
    );

    let now = Clock::get()?.unix_timestamp;
    let last = accounts.fund.last_fee_accrual_timestamp();
    require!(now > last, FundError::NoTimeElapsed);

    let elapsed_seconds = (now - last) as u64;
    let total_shares = accounts.fund.total_shares();
    let fee_bps = accounts.fund.fee_bps();
    let fund_index = accounts.fund.index();
    let fund_bump = accounts.fund.bump();

    // fee_shares = ceil(total_shares * fee_bps * elapsed / (10_000 * SECONDS_PER_YEAR)).
    // The fee is owed to the manager, so it rounds up: a fraction of a share
    // becomes a whole share, and the holders bear the rounding.
    let denominator = (10_000u128)
        .checked_mul(SECONDS_PER_YEAR as u128)
        .ok_or(FundError::MathOverflow)?;
    let fee_shares: u64 = (total_shares as u128)
        .checked_mul(fee_bps as u128)
        .ok_or(FundError::MathOverflow)?
        .checked_mul(elapsed_seconds as u128)
        .ok_or(FundError::MathOverflow)?
        .div_ceil(denominator)
        .try_into()
        .map_err(|_| FundError::MathOverflow)?;

    // Advance the accrual clock even when the fee is zero (no supply, or no fee).
    accounts.fund.set_last_fee_accrual_timestamp(now)?;
    if fee_shares == 0 {
        return Ok(());
    }
    accounts.fund.set_total_shares(
        total_shares
            .checked_add(fee_shares)
            .ok_or(FundError::MathOverflow)?,
    )?;

    // Mint fee shares to the manager; the fund PDA signs as mint authority.
    let seeds = Fund::seeds(&fund_index).with_bump(fund_bump);
    token::mint_to(
        &accounts.token_program,
        &mut accounts.share_mint,
        &mut accounts.manager_share_account,
        &accounts.fund,
        fee_shares,
    )
    .invoke_signed(&seeds)?;

    Ok(())
}
