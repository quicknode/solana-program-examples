use {
    crate::{
        error::AmmError,
        liquidity::{deposit_and_mint_lp_tokens, LiquidityDepositAccounts},
        state::{Config, PoolConfig},
        ConfigPda, LiquidityMintPda, PoolPda,
    },
    quasar_lang::prelude::*,
    quasar_spl::prelude::*,
};

/// Seeds reference the `config`, `mint_a`, and `mint_b` account addresses,
/// which must be provided as separate account inputs.
#[derive(Accounts)]
pub struct DepositLiquidityAccountConstraints {
    #[account(address = ConfigPda::seeds())]
    pub config: Account<Config>,
    /// Owns both reserves and is the LP mint's authority; signs the mint_to.
    #[account(
        address = PoolPda::seeds(config.address(), mint_a.address(), mint_b.address()),
        has_one(pool_a) @ AmmError::InvalidPoolVault,
        has_one(pool_b) @ AmmError::InvalidPoolVault,
    )]
    pub pool_config: Account<PoolConfig>,
    /// Makes the deposit and receives the LP tokens.
    pub depositor: Signer,
    /// LP mint at the LiquidityMintPda.
    ///
    /// Typed as `InterfaceAccount<Mint>` rather than `Account<Mint>` because
    /// newer quasar-lang requires `T: Discriminator` when combining `address =`
    /// with `Account<T>` (it reads `T::BUMP_OFFSET`). SPL `Mint` doesn't
    /// implement `Discriminator`; `InterfaceAccount` takes the generic
    /// existing-account verifier path that doesn't need it.
    #[account(mut, address = LiquidityMintPda::seeds(config.address(), mint_a.address(), mint_b.address()))]
    pub liquidity_provider_mint: InterfaceAccount<Mint>,
    pub mint_a: Account<Mint>,
    pub mint_b: Account<Mint>,
    /// Pool's token A reserve.
    #[account(mut)]
    pub pool_a: Account<Token>,
    /// Pool's token B reserve.
    #[account(mut)]
    pub pool_b: Account<Token>,
    /// Depositor's LP token account.
    #[account(
        mut,
        init(idempotent),
        payer = payer,
        token(mint = liquidity_provider_mint, authority = depositor, token_program = token_program),
    )]
    pub liquidity_provider_token: Account<Token>,
    /// Depositor's token A account.
    #[account(mut)]
    pub token_a: Account<Token>,
    /// Depositor's token B account.
    #[account(mut)]
    pub token_b: Account<Token>,
    #[account(mut)]
    pub payer: Signer,
    pub token_program: Program<TokenProgram>,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
pub fn handle_deposit_liquidity(
    accounts: &mut DepositLiquidityAccountConstraints,
    amount_a: u64,
    amount_b: u64,
    minimum_lp_tokens_out: u64,
    bumps: &DepositLiquidityAccountConstraintsBumps,
) -> Result<(), ProgramError> {
    // Fail fast if the depositor lacks the requested balance. Never silently
    // clamp to the available balance: callers expect their requested amount to
    // be the amount actually deposited (slippage logic builds on top of it).
    let depositor_a = accounts.token_a.amount();
    let depositor_b = accounts.token_b.amount();
    if amount_a > depositor_a || amount_b > depositor_b {
        return Err(AmmError::InsufficientBalance.into());
    }

    // LP curve runs on *effective* reserves (vault balance minus admin's
    // accumulated fee claim). The admin's owed slice is a fixed obligation,
    // not LP-claimable capital, so it must not affect the deposit ratio.
    // checked_sub: a raw `-` would wrap silently on a BPF release build if the
    // owed slice ever exceeded the vault balance.
    let pool_a_amount = accounts
        .pool_a
        .amount()
        .checked_sub(accounts.pool_config.admin_fees_owed_a())
        .ok_or(AmmError::MathOverflow)?;
    let pool_b_amount = accounts
        .pool_b
        .amount()
        .checked_sub(accounts.pool_config.admin_fees_owed_b())
        .ok_or(AmmError::MathOverflow)?;

    // Every pool opens with its creator's deposit in `initialize_pool`, and
    // neither a withdrawal nor a swap can empty a reserve (the
    // `MINIMUM_LIQUIDITY` floor stays behind, and a swap's output is always
    // less than the reserve it comes from), so both effective reserves are
    // positive here. The check keeps the ratio math from dividing by zero if
    // that ever stopped being true, rather than letting a depositor set the
    // price of a pool that has none.
    require!(
        pool_a_amount > 0 && pool_b_amount > 0,
        AmmError::EmptyPoolReserve
    );

    // Clamp the caller's (amount_a, amount_b) to the current pool ratio.
    //
    // Callers should quote both amounts at the pool's current ratio. The ratio
    // can move before the transaction lands, so at most one amount is used in
    // full and the other is scaled DOWN to the ratio at landing. Each amount is
    // an upper bound on what is spent, and the amount a side is set above its
    // quote is the price move the depositor accepts on that side: a side passed
    // well above its quote is spent at whatever ratio the pool holds when the
    // deposit lands (see the `minimum_lp_tokens_out` check below). The clamp is
    // Uniswap V2's `_addLiquidity` pattern: try the full `amount_a` first and
    // compute the token B it requires; if that fits within the caller's
    // `amount_b`, done - otherwise `amount_b` is the binding side, so use it in
    // full and scale `amount_a` down. Branching on which USER amount is binding
    // (never on reserve sizes) guarantees neither side is ever scaled UP past
    // what the caller offered and the balance check above verified.
    //
    // All ratio math is u128 with checked arithmetic: `amount * reserve` can
    // overflow u64, and the final narrowing uses try_from so an oversized
    // result is a named error, not a truncation.
    // Round down: this can only ask the depositor for *less* of the other
    // token than perfect-ratio, which favours the pool by a sub-minor-unit
    // amount and matches Uniswap V2.
    let amount_b_required = (amount_a as u128)
        .checked_mul(pool_b_amount as u128)
        .ok_or(AmmError::MathOverflow)?
        .checked_div(pool_a_amount as u128)
        .ok_or(AmmError::MathOverflow)?;
    let (amount_a, amount_b) = if amount_b_required <= amount_b as u128 {
        // The caller's `amount_b` covers the ratio: use the full `amount_a`
        // and clamp `amount_b` down.
        let amount_b_required =
            u64::try_from(amount_b_required).map_err(|_| AmmError::MathOverflow)?;
        (amount_a, amount_b_required)
    } else {
        // `amount_b` is the binding side: use it in full and clamp `amount_a`
        // down to what the ratio needs.
        let amount_a_required = (amount_b as u128)
            .checked_mul(pool_a_amount as u128)
            .ok_or(AmmError::MathOverflow)?
            .checked_div(pool_b_amount as u128)
            .ok_or(AmmError::MathOverflow)?;
        let amount_a_required =
            u64::try_from(amount_a_required).map_err(|_| AmmError::MathOverflow)?;
        (amount_a_required, amount_b)
    };

    // After clamping, both sides must contribute something. If either side
    // rounds to zero the deposit is too small to register at the current
    // ratio. Fail rather than mint zero-priced LP shares.
    if amount_a == 0 || amount_b == 0 {
        return Err(AmmError::DepositAmountTooSmall.into());
    }

    // LP-mint math: liquidity = min(a * total / pool_a, b * total / pool_b)
    // with total = supply + MINIMUM_LIQUIDITY, proportional to the depositor's
    // share of each reserve. The geometric mean must not be used here: it
    // breaks proportionality once the pool has existing supply. `total` is
    // the divisor withdraw_liquidity uses, so a deposit is minted exactly the
    // share it can later redeem, and an attacker who donates to the vaults to
    // round a later deposit down to zero must donate at least
    // MINIMUM_LIQUIDITY + 1 times that deposit, most of which then belongs to
    // the floor. Dividing by the bare supply would let a donation as large as
    // the deposit do it. The floor itself is withheld from the creator's
    // deposit in `initialize_pool` (see `liquidity::initial_lp_amount`).
    let total_supply = (accounts.liquidity_provider_mint.supply() as u128)
        .checked_add(crate::MINIMUM_LIQUIDITY as u128)
        .ok_or(AmmError::MathOverflow)?;
    let from_a = (amount_a as u128)
        .checked_mul(total_supply)
        .ok_or(AmmError::MathOverflow)?
        .checked_div(pool_a_amount as u128)
        .ok_or(AmmError::MathOverflow)?;
    let from_b = (amount_b as u128)
        .checked_mul(total_supply)
        .ok_or(AmmError::MathOverflow)?
        .checked_div(pool_b_amount as u128)
        .ok_or(AmmError::MathOverflow)?;
    let liquidity: u64 = u64::try_from(from_a.min(from_b)).map_err(|_| AmmError::MathOverflow)?;

    // Reject deposits too small to mint any LP tokens (skill: never mint
    // zero-priced shares).
    if liquidity == 0 {
        return Err(AmmError::DepositTooSmall.into());
    }

    // Depositor's slippage protection: the caller passes the lowest LP amount
    // they will accept (computed offchain at quote time). When both amounts
    // were quoted at the current ratio, a shift in the pool ratio before the
    // deposit lands makes the clamp use a smaller pair and the LP mint drops;
    // this check reverts once it falls below the floor.
    //
    // It does not protect a side passed well above its quote. A trade that
    // sells that token into the pool first lowers the other side's reserve, so
    // the side used in full mints *more* LP and clears this minimum, while the
    // clamp pulls the loose side up to the moved ratio. The depositor buys in
    // at the moved price, so once trading restores the price their LP tokens
    // redeem for less than they paid, and the trader can profit by trading
    // back, depending on the fee, the pool's depth and how loose the bound is
    // (`loose_deposit_amount_is_spent_at_a_moved_price`).
    //
    // The clamp above caps how much of each token can be spent; only a pair
    // quoted at the current ratio also bounds the price.
    require!(
        liquidity >= minimum_lp_tokens_out,
        AmmError::DepositBelowMinimum
    );

    deposit_and_mint_lp_tokens(
        LiquidityDepositAccounts {
            token_program: &accounts.token_program,
            pool_config: &accounts.pool_config,
            pool_config_bump: bumps.pool_config,
            mint_a: &accounts.mint_a,
            mint_b: &accounts.mint_b,
            pool_a: &accounts.pool_a,
            pool_b: &accounts.pool_b,
            depositor: &accounts.depositor,
            depositor_token_a: &accounts.token_a,
            depositor_token_b: &accounts.token_b,
            liquidity_provider_mint: &accounts.liquidity_provider_mint,
            liquidity_provider_token: &accounts.liquidity_provider_token,
        },
        amount_a,
        amount_b,
        liquidity,
    )
}
