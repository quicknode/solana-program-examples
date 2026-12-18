use {
    crate::{
        ConfigPda, LiquidityMintPda, PoolPda,
        error::AmmError,
        state::{Config, PoolConfig},
        token_calls::transfer_checked,
    },
    quasar_lang::prelude::*,
    quasar_spl::prelude::*,
};

#[derive(Accounts)]
pub struct WithdrawLiquidityAccountConstraints {
    #[account(seeds())]
    pub config: Pda<Account<Config>, ConfigPda>,
    /// Owns both reserves and signs the transfers out of them.
    #[account(
        seeds(config, mint_a, mint_b),
        has_one(pool_a @ AmmError::InvalidPoolVault),
        has_one(pool_b @ AmmError::InvalidPoolVault),
    )]
    pub pool_config: Pda<Account<PoolConfig>, PoolPda>,
    pub depositor: Signer,
    /// LP mint at the LiquidityMintPda.
    #[account(mut, seeds(config, mint_a, mint_b))]
    pub liquidity_provider_mint: Pda<InterfaceAccount<Mint>, LiquidityMintPda>,
    #[account(mut)]
    pub mint_a: InterfaceAccount<Mint>,
    #[account(mut)]
    pub mint_b: InterfaceAccount<Mint>,
    #[account(mut)]
    pub pool_a: InterfaceAccount<TokenAccount>,
    #[account(mut)]
    pub pool_b: InterfaceAccount<TokenAccount>,
    #[account(mut)]
    pub liquidity_provider_token: InterfaceAccount<TokenAccount>,
    #[account(
        init(payer = payer, idempotent),
        token(mint = mint_a, authority = depositor),
    )]
    pub token_a: InterfaceAccount<TokenAccount>,
    #[account(
        init(payer = payer, idempotent),
        token(mint = mint_b, authority = depositor),
    )]
    pub token_b: InterfaceAccount<TokenAccount>,
    #[account(mut)]
    pub payer: Signer,
    pub token_program: Program<Token>,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
pub fn handle_withdraw_liquidity(
    accounts: &mut WithdrawLiquidityAccountConstraints,
    amount: u64,
    minimum_token_a_out: u64,
    minimum_token_b_out: u64,
) -> Result<()> {
    // Compute proportional amounts. LPs withdraw a share of the *effective*
    // reserves (vault balance minus the admin's accumulated fee claim).
    // The admin's owed slice physically stays in the vaults but is not
    // distributed to exiting LPs - it's swept separately via
    // `claim_admin_fees`.
    // checked_sub: admin_fees_owed is an invariant subset of the vault balance;
    // a raw `-` would wrap silently on a BPF release build if that ever broke.
    let effective_pool_a = accounts
        .pool_a
        .amount()
        .checked_sub(accounts.pool_config.admin_fees_owed_a())
        .ok_or(AmmError::MathOverflow)?;
    let effective_pool_b = accounts
        .pool_b
        .amount()
        .checked_sub(accounts.pool_config.admin_fees_owed_b())
        .ok_or(AmmError::MathOverflow)?;
    let total_liquidity = accounts
        .liquidity_provider_mint
        .supply()
        .checked_add(crate::MINIMUM_LIQUIDITY)
        .ok_or(AmmError::MathOverflow)?;

    let amount_a_u128 = (amount as u128)
        .checked_mul(effective_pool_a as u128)
        .ok_or(AmmError::MathOverflow)?
        .checked_div(total_liquidity as u128)
        .ok_or(AmmError::MathOverflow)?;
    let amount_a = u64::try_from(amount_a_u128).map_err(|_| AmmError::MathOverflow)?;

    let amount_b_u128 = (amount as u128)
        .checked_mul(effective_pool_b as u128)
        .ok_or(AmmError::MathOverflow)?
        .checked_div(total_liquidity as u128)
        .ok_or(AmmError::MathOverflow)?;
    let amount_b = u64::try_from(amount_b_u128).map_err(|_| AmmError::MathOverflow)?;

    // LP's slippage protection: if the pool ratio shifted between the LP
    // quoting their exit and this transaction landing (e.g. a big swap
    // drained one side), the proportional share comes back with a different
    // mix than expected. Revert so the LP can requote.
    require!(
        amount_a >= minimum_token_a_out,
        AmmError::WithdrawalBelowMinimum
    );
    require!(
        amount_b >= minimum_token_b_out,
        AmmError::WithdrawalBelowMinimum
    );

    // `pool_config` owns the reserves and signs the transfers out of them.
    // Seed order matches PoolPda: [config, mint_a, mint_b, bump].
    let config = *accounts.config.address();
    let mint_a = *accounts.mint_a.address();
    let mint_b = *accounts.mint_b.address();
    let signer = PoolPda::seeds(&config, &mint_a, &mint_b).with_bump(accounts.pool_config.bump());

    // Transfer token A from pool to depositor.
    let decimals = accounts.mint_a.decimals();
    transfer_checked(
        &accounts.token_program,
        &mut accounts.pool_a,
        &accounts.mint_a,
        &mut accounts.token_a,
        &accounts.pool_config,
        amount_a,
        decimals,
    )
    .invoke_signed(&signer)?;

    // Transfer token B from pool to depositor.
    let decimals = accounts.mint_b.decimals();
    transfer_checked(
        &accounts.token_program,
        &mut accounts.pool_b,
        &accounts.mint_b,
        &mut accounts.token_b,
        &accounts.pool_config,
        amount_b,
        decimals,
    )
    .invoke_signed(&signer)?;

    // Burn LP tokens.
    token::burn(
        &accounts.token_program,
        &mut accounts.liquidity_provider_token,
        &mut accounts.liquidity_provider_mint,
        &accounts.depositor,
        amount,
    )
    .invoke()?;

    Ok(())
}
