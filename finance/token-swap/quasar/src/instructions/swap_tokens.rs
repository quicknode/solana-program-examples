use {
    crate::{
        BASIS_POINTS_DIVISOR, ConfigPda, PoolPda,
        error::AmmError,
        state::{Config, PoolConfig},
        token_calls::transfer_checked,
    },
    quasar_lang::prelude::*,
    quasar_spl::prelude::*,
};

/// `pool_config` is mutable because each swap accumulates the admin's slice
/// of the trading fee into `admin_fees_owed_a` / `admin_fees_owed_b`. It also
/// owns both reserves and signs the outbound transfer with its own seeds.
#[derive(Accounts)]
pub struct SwapTokensAccountConstraints {
    #[account(seeds())]
    pub config: Pda<Account<Config>, ConfigPda>,
    #[account(
        mut,
        seeds(config, mint_a, mint_b),
        has_one(pool_a @ AmmError::InvalidPoolVault),
        has_one(pool_b @ AmmError::InvalidPoolVault),
    )]
    pub pool_config: Pda<Account<PoolConfig>, PoolPda>,
    pub trader: Signer,
    pub mint_a: InterfaceAccount<Mint>,
    pub mint_b: InterfaceAccount<Mint>,
    #[account(mut)]
    pub pool_a: InterfaceAccount<TokenAccount>,
    #[account(mut)]
    pub pool_b: InterfaceAccount<TokenAccount>,
    #[account(
        init(payer = payer, idempotent),
        token(mint = mint_a, authority = trader),
    )]
    pub token_a: InterfaceAccount<TokenAccount>,
    #[account(
        init(payer = payer, idempotent),
        token(mint = mint_b, authority = trader),
    )]
    pub token_b: InterfaceAccount<TokenAccount>,
    #[account(mut)]
    pub payer: Signer,
    pub token_program: Program<Token>,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
pub fn handle_swap_tokens(
    accounts: &mut SwapTokensAccountConstraints,
    input_is_token_a: bool,
    input_amount: u64,
    min_output_amount: u64,
) -> Result<()> {
    // Never silently clamp the input to the trader's balance: the trader's
    // min_output_amount is computed against the input they requested, so
    // clamping would let the swap fill at terms they never agreed to. Fail
    // fast instead and let the client re-quote.
    let trader_balance = if input_is_token_a {
        accounts.token_a.amount()
    } else {
        accounts.token_b.amount()
    };
    if input_amount > trader_balance {
        return Err(AmmError::InsufficientBalance.into());
    }
    let input = input_amount;

    // Split the trading fee between LPs and the admin.
    //   fee_amount    = total fee charged on the input side
    //   admin_portion = admin's slice (accumulates as a virtual claim)
    //   lp_portion    = fee_amount - admin_portion (stays in the reserves,
    //                   boosting LP yield)
    // The admin's slice is *not* transferred immediately; it bumps
    // `pool_config.admin_fees_owed_<input_side>` and is swept later by
    // `claim_admin_fees`. This saves a CPI per swap. u128 + checked: the
    // intermediate `input * fee` can overflow u64; multiply before divide.
    // Both divisions round up: a fee that is not a whole number of minor
    // units costs the trader one more unit rather than the pool one less,
    // and the admin's slice of it rounds up against the LPs for the same
    // reason. `taxed_input`, the trader's side, is what remains after the
    // ceiled fee. `fee < 10_000`, so the ceiling of `input * fee / 10_000`
    // is at most `input` and fits a u64; the admin portion is at most the
    // fee by the same argument.
    let fee = accounts.config.fee() as u128;
    let admin_share_bps = accounts.config.admin_share_bps() as u128;
    let fee_amount_u128 = (input as u128)
        .checked_mul(fee)
        .ok_or(AmmError::MathOverflow)?
        .div_ceil(BASIS_POINTS_DIVISOR as u128);
    let fee_amount = u64::try_from(fee_amount_u128).map_err(|_| AmmError::MathOverflow)?;
    let admin_portion_u128 = (fee_amount as u128)
        .checked_mul(admin_share_bps)
        .ok_or(AmmError::MathOverflow)?
        .div_ceil(BASIS_POINTS_DIVISOR as u128);
    let admin_portion = u64::try_from(admin_portion_u128).map_err(|_| AmmError::MathOverflow)?;
    let taxed_input = input
        .checked_sub(fee_amount)
        .ok_or(AmmError::MathOverflow)?;

    // Effective reserves = raw vault balance - admin's accumulated claim.
    // The constant-product curve runs on the LP-claimable portion only, so
    // the admin's outstanding fees do not contribute to LP yield and do not
    // distort the price. checked_sub: a raw `-` would wrap silently on a BPF
    // release build if the owed slice ever exceeded the vault balance.
    let pool_a_raw = accounts.pool_a.amount();
    let pool_b_raw = accounts.pool_b.amount();
    let owed_a = accounts.pool_config.admin_fees_owed_a();
    let owed_b = accounts.pool_config.admin_fees_owed_b();
    let effective_pool_a = pool_a_raw
        .checked_sub(owed_a)
        .ok_or(AmmError::MathOverflow)?;
    let effective_pool_b = pool_b_raw
        .checked_sub(owed_b)
        .ok_or(AmmError::MathOverflow)?;

    // Refuse to trade against an empty reserve. If the input side's effective
    // reserve were 0, the constant-product formula below would output the
    // ENTIRE opposite reserve (output = taxed_input * other / (0 + taxed_input)
    // = other), draining that side - and the end-of-swap
    // `new_invariant >= invariant` check would NOT catch it, because the
    // pre-trade product k = 0 * other = 0 makes `0 >= 0` hold vacuously. A
    // bootstrapped pool keeps both sides positive (the MINIMUM_LIQUIDITY floor
    // on the first deposit, and swaps preserve the product), but tokens sent
    // straight to a reserve before the first deposit leave one side funded and
    // the other empty, and the curve's solvency must not rest on that never
    // happening.
    require!(
        effective_pool_a > 0 && effective_pool_b > 0,
        AmmError::EmptyPoolReserve
    );

    let output_u128 = if input_is_token_a {
        (taxed_input as u128)
            .checked_mul(effective_pool_b as u128)
            .ok_or(AmmError::MathOverflow)?
            .checked_div(
                (effective_pool_a as u128)
                    .checked_add(taxed_input as u128)
                    .ok_or(AmmError::MathOverflow)?,
            )
            .ok_or(AmmError::MathOverflow)?
    } else {
        (taxed_input as u128)
            .checked_mul(effective_pool_a as u128)
            .ok_or(AmmError::MathOverflow)?
            .checked_div(
                (effective_pool_b as u128)
                    .checked_add(taxed_input as u128)
                    .ok_or(AmmError::MathOverflow)?,
            )
            .ok_or(AmmError::MathOverflow)?
    };
    let output = u64::try_from(output_u128).map_err(|_| AmmError::MathOverflow)?;

    // Trader's slippage protection: revert if the pool moved between quote
    // and landing and the output dropped below the trader's floor.
    require!(output >= min_output_amount, AmmError::SlippageExceeded);

    // Record invariant on the *effective* reserves before the trade. Using
    // raw balances would let the admin's accumulated fees count toward LP
    // yield (wrong).
    let invariant = (effective_pool_a as u128)
        .checked_mul(effective_pool_b as u128)
        .ok_or(AmmError::MathOverflow)?;

    // Accumulate the admin's slice on the *input* side. The fee always comes
    // off the input, so the admin's claim grows in the input token. A failed
    // transfer reverts the whole transaction, so the accumulator update can
    // never outlive a failed transfer.
    let (new_owed_a, new_owed_b) = if input_is_token_a {
        (
            owed_a
                .checked_add(admin_portion)
                .ok_or(AmmError::MathOverflow)?,
            owed_b,
        )
    } else {
        (
            owed_a,
            owed_b
                .checked_add(admin_portion)
                .ok_or(AmmError::MathOverflow)?,
        )
    };
    accounts.pool_config.set_admin_fees_owed_a(new_owed_a)?;
    accounts.pool_config.set_admin_fees_owed_b(new_owed_b)?;

    // Interactions: the token transfers, after state is written. `pool_config`
    // owns the reserves and signs the outbound transfer with its own seeds.
    // Seed order matches PoolPda: [config, mint_a, mint_b, bump].
    let config = *accounts.config.address();
    let mint_a = *accounts.mint_a.address();
    let mint_b = *accounts.mint_b.address();
    let signer = PoolPda::seeds(&config, &mint_a, &mint_b).with_bump(accounts.pool_config.bump());
    let decimals_a = accounts.mint_a.decimals();
    let decimals_b = accounts.mint_b.decimals();

    if input_is_token_a {
        // Trader sends token A to pool.
        transfer_checked(
            &accounts.token_program,
            &mut accounts.token_a,
            &accounts.mint_a,
            &mut accounts.pool_a,
            &accounts.trader,
            input,
            decimals_a,
        )
        .invoke()?;
        // Pool sends token B to trader (signed).
        transfer_checked(
            &accounts.token_program,
            &mut accounts.pool_b,
            &accounts.mint_b,
            &mut accounts.token_b,
            &accounts.pool_config,
            output,
            decimals_b,
        )
        .invoke_signed(&signer)?;
    } else {
        // Pool sends token A to trader (signed).
        transfer_checked(
            &accounts.token_program,
            &mut accounts.pool_a,
            &accounts.mint_a,
            &mut accounts.token_a,
            &accounts.pool_config,
            output,
            decimals_a,
        )
        .invoke_signed(&signer)?;
        // Trader sends token B to pool.
        transfer_checked(
            &accounts.token_program,
            &mut accounts.token_b,
            &accounts.mint_b,
            &mut accounts.pool_b,
            &accounts.trader,
            input,
            decimals_b,
        )
        .invoke()?;
    }

    // Verify invariant holds on the LP-claimable (effective) reserves, read
    // from the vaults after the transfers have landed rather than computed
    // from the amounts this handler meant to move. A check on computed figures
    // only re-runs the math above; reading the vaults also catches a transfer
    // that moved something other than what the math said. The transfers are
    // built by hand, so Quasar checks both reserves again (`reload()`) before
    // `amount()` reads the balances the CPIs just wrote.
    // u128 + checked throughout - a raw `-` could wrap on extreme values.
    accounts.pool_a.reload()?;
    accounts.pool_b.reload()?;
    let new_effective_a = (accounts.pool_a.amount() as u128)
        .checked_sub(new_owed_a as u128)
        .ok_or(AmmError::MathOverflow)?;
    let new_effective_b = (accounts.pool_b.amount() as u128)
        .checked_sub(new_owed_b as u128)
        .ok_or(AmmError::MathOverflow)?;
    let new_invariant = new_effective_a
        .checked_mul(new_effective_b)
        .ok_or(AmmError::MathOverflow)?;

    require!(new_invariant >= invariant, AmmError::InvariantViolated);

    Ok(())
}
