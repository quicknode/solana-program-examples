//! The two things every liquidity deposit ends with, shared by
//! `initialize_pool` (the creator's first deposit) and `deposit_liquidity`
//! (every later one): moving both tokens into the reserves and minting LP
//! tokens signed by `pool_config`. Only the arithmetic that decides the
//! amounts differs between the two handlers, and the first deposit's
//! arithmetic lives here too so there is one copy of it.

use {
    crate::{MINIMUM_LIQUIDITY, PoolPda, error::AmmError, state::PoolConfig, token_calls},
    quasar_lang::prelude::*,
    quasar_spl::prelude::*,
};

/// Integer sqrt via Newton's method. Operates on `u128` so it can handle the
/// product `amount_a * amount_b` (each is a `u64`, product can fill the full
/// `u128`). Floors the result, which matches Uniswap V2's `Math.sqrt` and
/// keeps the first deposit's LP-mint rounding in the pool's favour.
pub fn integer_sqrt(n: u128) -> u128 {
    if n < 2 {
        return n;
    }
    let mut x = n;
    let mut y = x.div_ceil(2);
    while y < x {
        x = y;
        y = (x + n / x) / 2;
    }
    x
}

/// LP tokens minted to the creator for the deposit that opens a pool:
/// `sqrt(amount_a * amount_b) - MINIMUM_LIQUIDITY`. A deposit whose square
/// root is at or below `MINIMUM_LIQUIDITY` fails with `DepositTooSmall`, so
/// the smallest pool that opens leaves its creator at least 1 LP token.
///
/// The `MINIMUM_LIQUIDITY` floor is never minted to anyone. From then on
/// `deposit_liquidity` and `withdraw_liquidity` divide by
/// `lp_supply + MINIMUM_LIQUIDITY`, so the floor counts as supply that nobody
/// holds. Its share of the reserves stays in the pool, claimable by nobody. An
/// attacker who inflates the value behind each share by donating to the vaults
/// inflates the value behind those units too, and loses that part of the
/// donation. (Uniswap V2 instead mints the floor to the zero address; here, if
/// every LP token is burned, the floor's leftover reserves stay behind and the
/// next depositor mints against them through `deposit_liquidity`'s
/// proportional formula.)
///
/// `u128` with checked arithmetic: `amount_a * amount_b` can fill the full
/// `u128`.
pub fn initial_lp_amount(amount_a: u64, amount_b: u64) -> Result<u64> {
    let product = (amount_a as u128)
        .checked_mul(amount_b as u128)
        .ok_or(AmmError::MathOverflow)?;
    let sqrt_product = u64::try_from(integer_sqrt(product)).map_err(|_| AmmError::MathOverflow)?;
    if sqrt_product <= MINIMUM_LIQUIDITY {
        return Err(AmmError::DepositTooSmall.into());
    }
    sqrt_product
        .checked_sub(MINIMUM_LIQUIDITY)
        .ok_or_else(|| AmmError::MathOverflow.into())
}

/// The accounts a deposit moves tokens between. `pool_config` owns both
/// reserves and is the LP mint's authority, so it signs the mint with its own
/// seeds `[config, mint_a, mint_b, bump]`; the bump is the one its `Pda`
/// found, since `PoolConfig` does not store it.
///
/// Generic over the reserves', LP mint's and LP token account's wrappers
/// because `initialize_pool` creates them in its handler (`Pda<UncheckedAccount,
/// ..>` and `Signer`) and `deposit_liquidity` reads existing ones
/// (`InterfaceAccount<..>`); the CPIs only need the accounts.
pub struct LiquidityDepositAccounts<'a, ReserveA, ReserveB, LpMint, LpToken> {
    pub token_program: &'a Program<Token>,
    pub pool_config: &'a Pda<Account<PoolConfig>, PoolPda>,
    pub mint_a: &'a InterfaceAccount<Mint>,
    pub mint_b: &'a InterfaceAccount<Mint>,
    pub pool_a: &'a mut ReserveA,
    pub pool_b: &'a mut ReserveB,
    pub depositor: &'a Signer,
    pub depositor_token_a: &'a mut InterfaceAccount<TokenAccount>,
    pub depositor_token_b: &'a mut InterfaceAccount<TokenAccount>,
    pub liquidity_provider_mint: &'a mut LpMint,
    pub liquidity_provider_token: &'a mut LpToken,
}

/// Moves `amount_a` and `amount_b` from the depositor's token accounts into
/// the reserves, then mints `lp_amount` LP tokens to the depositor. The
/// caller has already decided all three amounts.
///
/// `transfer_checked` carries the mint and decimals through the CPI, so a
/// wrong-mint or wrong-decimals account fails at the token program instead of
/// moving the wrong quantity.
#[inline(always)]
pub fn deposit_and_mint_lp_tokens<
    ReserveA: Wrapper,
    ReserveB: Wrapper,
    LpMint: Wrapper,
    LpToken: Wrapper,
>(
    accounts: LiquidityDepositAccounts<'_, ReserveA, ReserveB, LpMint, LpToken>,
    amount_a: u64,
    amount_b: u64,
    lp_amount: u64,
) -> Result<()> {
    token_calls::transfer_checked(
        accounts.token_program,
        accounts.depositor_token_a,
        accounts.mint_a,
        accounts.pool_a,
        accounts.depositor,
        amount_a,
        accounts.mint_a.decimals(),
    )
    .invoke()?;
    token_calls::transfer_checked(
        accounts.token_program,
        accounts.depositor_token_b,
        accounts.mint_b,
        accounts.pool_b,
        accounts.depositor,
        amount_b,
        accounts.mint_b.decimals(),
    )
    .invoke()?;

    // Seed order matches PoolPda: [config, mint_a, mint_b, bump], read from
    // the pool's own record rather than from the mint accounts handed in.
    let pool_config = accounts.pool_config;
    let signer = PoolPda::seeds(
        pool_config.config(),
        pool_config.mint_a(),
        pool_config.mint_b(),
    )
    .with_bump(pool_config.bump());
    token::mint_to(
        accounts.token_program,
        accounts.liquidity_provider_mint,
        accounts.liquidity_provider_token,
        pool_config,
        lp_amount,
    )
    .invoke_signed(&signer)
}
