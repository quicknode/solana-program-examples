use {
    crate::{
        ConfigPda, LiquidityMintPda, PoolAPda, PoolBPda, PoolPda,
        error::AmmError,
        liquidity::{LiquidityDepositAccounts, deposit_and_mint_lp_tokens, initial_lp_amount},
        state::{Config, PoolConfig},
        token_calls::{MINT_LEN, TOKEN_ACCOUNT_LEN, initialize_account3, initialize_mint2},
    },
    quasar_lang::{pda::SignerSeeds, prelude::*, system, sysvar::RentSource, wrapper::ProgramId},
    quasar_spl::prelude::*,
};

/// Seeds:
/// - `pool_config = [config, mint_a, mint_b]`
/// - `liquidity_provider_mint = [b"liquidity", config, mint_a, mint_b]`
/// - `pool_a = [b"pool_a", pool_config]`, `pool_b = [b"pool_b", pool_config]`
///
/// `pool_config` owns both reserves and is the LP mint's mint authority; it
/// signs for them with its own seeds. `liquidity_provider_mint` derives at a
/// different onchain address than the Anchor sibling because
/// `#[derive(Seeds)]` emits the literal prefix first. Internally consistent
/// within this program.
///
/// Quasar 0.2.0's `init(..), mint(..)` and `init(..), token(..)` take no
/// `seeds`, and a token account `init` creates runs before the handler, when
/// the LP mint it names does not exist yet. So the LP mint, both reserves and
/// the creator's LP token account are declared as plain accounts and created
/// in the handler, in the order 0.1.0's constraints created them.
#[derive(Accounts)]
pub struct InitializePoolAccountConstraints {
    #[account(seeds())]
    pub config: Pda<Account<Config>, ConfigPda>,
    #[account(init(payer = payer), seeds(config, mint_a, mint_b))]
    pub pool_config: Pda<Account<PoolConfig>, PoolPda>,
    /// Liquidity token mint - created at a PDA; `pool_config` is its mint
    /// authority.
    #[account(mut, seeds(config, mint_a, mint_b))]
    pub liquidity_provider_mint: Pda<UncheckedAccount, LiquidityMintPda>,
    pub mint_a: InterfaceAccount<Mint>,
    /// `mint_a` must sort strictly below `mint_b`, so each pair of mints has
    /// exactly one pool. Without it an (X, Y) pool and a (Y, X) pool would
    /// both be valid and split the pair's liquidity between them.
    #[account(
        check(mint_a.address().as_ref() < mint_b.address().as_ref() @ AmmError::InvalidMintOrder),
    )]
    pub mint_b: InterfaceAccount<Mint>,
    /// Pool's token A reserve, owned by `pool_config`, at a PDA of the pool.
    #[account(mut, seeds(pool_config))]
    pub pool_a: Pda<UncheckedAccount, PoolAPda>,
    /// Pool's token B reserve, owned by `pool_config`, at a PDA of the pool.
    #[account(mut, seeds(pool_config))]
    pub pool_b: Pda<UncheckedAccount, PoolBPda>,
    /// Makes the first deposit and receives the first LP tokens.
    pub creator: Signer,
    /// The creator's token A account, the source of the first deposit.
    #[account(mut)]
    pub creator_token_a: InterfaceAccount<TokenAccount>,
    /// The creator's token B account, the source of the first deposit.
    #[account(mut)]
    pub creator_token_b: InterfaceAccount<TokenAccount>,
    /// The creator's LP token account, created here because the LP mint did
    /// not exist before this instruction. A new account, so it signs its own
    /// creation.
    #[account(mut)]
    pub liquidity_provider_token: Signer,
    #[account(mut)]
    pub payer: Signer,
    pub token_program: Program<Token>,
    pub system_program: Program<SystemProgram>,
    pub rent: Sysvar<Rent>,
}

/// Creates the pool and takes the creator's first deposit in the same
/// instruction. The first deposit sets the pool's price (the ratio of its
/// reserves), so a pool that existed empty between two transactions would let
/// whoever deposited first set the price for its creator. Taking the deposit
/// here means every pool has both reserves positive from the moment it
/// exists, and `deposit_liquidity` only ever clamps to a price the creator
/// chose.
#[inline(always)]
pub fn handle_initialize_pool(
    accounts: &mut InitializePoolAccountConstraints,
    amount_a: u64,
    amount_b: u64,
) -> Result<()> {
    require!(amount_a > 0 && amount_b > 0, AmmError::EmptyInitialDeposit);
    // Fail fast if the creator lacks the balance, as `deposit_liquidity` does.
    if amount_a > accounts.creator_token_a.amount() || amount_b > accounts.creator_token_b.amount()
    {
        return Err(AmmError::InsufficientBalance.into());
    }
    let lp_amount = initial_lp_amount(amount_a, amount_b)?;

    accounts.pool_config.set_inner(&PoolConfig {
        config: *accounts.config.address(),
        mint_a: *accounts.mint_a.address(),
        mint_b: *accounts.mint_b.address(),
        // Recorded so every later handler can check the reserves it is
        // handed are these two (`has_one(pool_a)`, `has_one(pool_b)`).
        pool_a: *accounts.pool_a.address(),
        pool_b: *accounts.pool_b.address(),
        // No swaps have happened yet, so the admin has no fee claim. These
        // accumulators are written by `swap_tokens` and zeroed by
        // `claim_admin_fees`.
        admin_fees_owed_a: 0,
        admin_fees_owed_b: 0,
    })?;

    let config = *accounts.config.address();
    let mint_a = *accounts.mint_a.address();
    let mint_b = *accounts.mint_b.address();
    let pool_config = *accounts.pool_config.address();
    let rent = RentSource::new(Some(accounts.rent.entry()));

    // The LP mint, at its PDA, with `pool_config` as its mint authority and no
    // freeze authority.
    let lp_mint_signer = LiquidityMintPda::seeds(&config, &mint_a, &mint_b)
        .with_bump(accounts.liquidity_provider_mint.bump());
    system::create(
        &accounts.system_program,
        &accounts.payer,
        &mut accounts.liquidity_provider_mint,
        MINT_LEN,
        &Token::ID,
        Some(&lp_mint_signer),
        &rent,
    )?;
    initialize_mint2(
        &accounts.token_program,
        &mut accounts.liquidity_provider_mint,
        6,
        &pool_config,
    )
    .invoke()?;

    // Both reserves, at their PDAs, owned by `pool_config`.
    let pool_a_signer = PoolAPda::seeds(&pool_config).with_bump(accounts.pool_a.bump());
    system::create(
        &accounts.system_program,
        &accounts.payer,
        &mut accounts.pool_a,
        TOKEN_ACCOUNT_LEN,
        &Token::ID,
        Some(&pool_a_signer),
        &rent,
    )?;
    initialize_account3(
        &accounts.token_program,
        &mut accounts.pool_a,
        &accounts.mint_a,
        &pool_config,
    )
    .invoke()?;
    let pool_b_signer = PoolBPda::seeds(&pool_config).with_bump(accounts.pool_b.bump());
    system::create(
        &accounts.system_program,
        &accounts.payer,
        &mut accounts.pool_b,
        TOKEN_ACCOUNT_LEN,
        &Token::ID,
        Some(&pool_b_signer),
        &rent,
    )?;
    initialize_account3(
        &accounts.token_program,
        &mut accounts.pool_b,
        &accounts.mint_b,
        &pool_config,
    )
    .invoke()?;

    // The creator's LP token account, a new account that signs its own
    // creation.
    system::create(
        &accounts.system_program,
        &accounts.payer,
        &mut accounts.liquidity_provider_token,
        TOKEN_ACCOUNT_LEN,
        &Token::ID,
        None::<&SignerSeeds<'_, 0>>,
        &rent,
    )?;
    initialize_account3(
        &accounts.token_program,
        &mut accounts.liquidity_provider_token,
        &accounts.liquidity_provider_mint,
        accounts.creator.address(),
    )
    .invoke()?;

    deposit_and_mint_lp_tokens(
        LiquidityDepositAccounts {
            token_program: &accounts.token_program,
            pool_config: &accounts.pool_config,
            mint_a: &accounts.mint_a,
            mint_b: &accounts.mint_b,
            pool_a: &mut accounts.pool_a,
            pool_b: &mut accounts.pool_b,
            depositor: &accounts.creator,
            depositor_token_a: &mut accounts.creator_token_a,
            depositor_token_b: &mut accounts.creator_token_b,
            liquidity_provider_mint: &mut accounts.liquidity_provider_mint,
            liquidity_provider_token: &mut accounts.liquidity_provider_token,
        },
        amount_a,
        amount_b,
        lp_amount,
    )
}
