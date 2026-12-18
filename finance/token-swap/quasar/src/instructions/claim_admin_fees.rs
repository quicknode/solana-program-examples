use {
    crate::{
        ConfigPda, PoolPda,
        error::AmmError,
        state::{Config, PoolConfig},
        token_calls::transfer_checked,
    },
    quasar_lang::prelude::*,
    quasar_spl::prelude::*,
};

/// Authorisation: `admin` is a `Signer` and must match `Config.admin`. The
/// handler checks it explicitly, so a mismatch fails with `Unauthorized`.
#[derive(Accounts)]
pub struct ClaimAdminFeesAccountConstraints {
    #[account(seeds())]
    pub config: Pda<Account<Config>, ConfigPda>,
    #[account(
        mut,
        seeds(config, mint_a, mint_b),
        has_one(pool_a @ AmmError::InvalidPoolVault),
        has_one(pool_b @ AmmError::InvalidPoolVault),
    )]
    pub pool_config: Pda<Account<PoolConfig>, PoolPda>,
    pub mint_a: InterfaceAccount<Mint>,
    pub mint_b: InterfaceAccount<Mint>,
    /// Pool's token-A reserve. The admin's owed token-A fees are paid out of
    /// this account.
    #[account(mut)]
    pub pool_a: InterfaceAccount<TokenAccount>,
    /// Pool's token-B reserve. The admin's owed token-B fees are paid out of
    /// this account.
    #[account(mut)]
    pub pool_b: InterfaceAccount<TokenAccount>,
    /// Must equal `Config.admin` (checked in the handler).
    pub admin: Signer,
    /// Admin's token-A receiving account. Must exist; not auto-created
    /// (keeps this handler small).
    #[account(mut)]
    pub admin_token_a: InterfaceAccount<TokenAccount>,
    /// Admin's token-B receiving account. Must exist; not auto-created.
    #[account(mut)]
    pub admin_token_b: InterfaceAccount<TokenAccount>,
    pub token_program: Program<Token>,
}

#[inline(always)]
pub fn handle_claim_admin_fees(accounts: &mut ClaimAdminFeesAccountConstraints) -> Result<()> {
    // Authorisation: only the address stored in `Config.admin` may call this.
    if *accounts.admin.address() != *accounts.config.admin() {
        return Err(AmmError::Unauthorized.into());
    }

    let owed_a = accounts.pool_config.admin_fees_owed_a();
    let owed_b = accounts.pool_config.admin_fees_owed_b();

    // Revert (rather than silently no-op) when there is nothing to sweep, so
    // the admin gets a clear signal the call was wasted. Matches the Anchor
    // variant's behaviour.
    require!(owed_a > 0 || owed_b > 0, AmmError::NothingToClaim);

    // Zero the accumulators. If a transfer below fails, the whole transaction
    // reverts, so the accumulators keep their values.
    accounts.pool_config.set_admin_fees_owed_a(0)?;
    accounts.pool_config.set_admin_fees_owed_b(0)?;

    // `pool_config` owns the reserves and signs the outbound transfers.
    // Seed order matches PoolPda: [config, mint_a, mint_b, bump].
    let config = *accounts.config.address();
    let mint_a = *accounts.mint_a.address();
    let mint_b = *accounts.mint_b.address();
    let signer = PoolPda::seeds(&config, &mint_a, &mint_b).with_bump(accounts.pool_config.bump());

    // Interactions: transfer the owed fees out of the pool reserves.
    if owed_a > 0 {
        let decimals = accounts.mint_a.decimals();
        transfer_checked(
            &accounts.token_program,
            &mut accounts.pool_a,
            &accounts.mint_a,
            &mut accounts.admin_token_a,
            &accounts.pool_config,
            owed_a,
            decimals,
        )
        .invoke_signed(&signer)?;
    }

    if owed_b > 0 {
        let decimals = accounts.mint_b.decimals();
        transfer_checked(
            &accounts.token_program,
            &mut accounts.pool_b,
            &accounts.mint_b,
            &mut accounts.admin_token_b,
            &accounts.pool_config,
            owed_b,
            decimals,
        )
        .invoke_signed(&signer)?;
    }

    Ok(())
}
