use {
    crate::{
        InitializeLendingMarketArgs,
        constants::{FIXED_POINT_SCALE, MINT_SPACE, TOKEN_ACCOUNT_SPACE},
        error::LendingError,
        logic::{accrue, now, snapshot_reserve},
        math::validate_config,
        state::{LendingMarket, LiquidityVaultPda, PriceFeed, Reserve, ShareMintPda},
        token_calls::{initialize_account3, initialize_mint2, transfer_checked},
    },
    quasar_lang::{error::Error, prelude::*, system, sysvar::RentSource, wrapper::ProgramId},
    quasar_spl::prelude::*,
};

// Mints and token accounts are `InterfaceAccount`s: Quasar 0.2.0's IDL build
// cannot describe the classic layout's `COption` fields. `Program<Token>`
// still limits every call to classic SPL Token.
//
// `LendingMarket` stores an `owner` field, and `has_one(owner)` would compare
// the program that owns the account instead (a wrapper's `owner()` wins), so
// the market owner is checked with `check(LendingMarket::owner_of(..) ..)`,
// failing with the `HasOne` error `has_one` reports.

// ---------------------------------------------------------------------------
// initialize_lending_market
// ---------------------------------------------------------------------------

#[derive(Accounts)]
#[data(InitializeLendingMarketArgs)]
pub struct InitializeLendingMarket {
    #[account(mut)]
    pub owner: Signer,
    // Seeded by `market_id` alone — owner is stored for auth, not in the address.
    #[account(init(payer = owner), seeds(data.market_id))]
    pub lending_market: Pda<Account<LendingMarket>>,
    pub quote_mint: InterfaceAccount<Mint>,
    pub system_program: Program<SystemProgram>,
}

impl InitializeLendingMarket {
    #[inline(always)]
    pub fn run(&mut self, market_id: u64) -> Result<()> {
        let bump = self.lending_market.bump();
        self.lending_market.set_inner(&LendingMarket {
            owner: *self.owner.address(),
            market_id,
            quote_mint: *self.quote_mint.address(),
            bump,
        })
    }
}

// ---------------------------------------------------------------------------
// initialize_reserve
// ---------------------------------------------------------------------------

#[derive(Accounts)]
pub struct InitializeReserve {
    #[account(mut)]
    pub owner: Signer,
    #[account(check(LendingMarket::owner_of(&lending_market) == owner.address() @ Error::HasOne))]
    pub lending_market: Account<LendingMarket>,
    #[account(init(payer = owner), seeds(lending_market, liquidity_mint))]
    pub reserve: Pda<Account<Reserve>>,
    pub liquidity_mint: InterfaceAccount<Mint>,
    /// Created and initialized as a token account (authority = reserve) in the handler.
    #[account(mut, seeds(reserve))]
    pub liquidity_vault: Pda<UncheckedAccount, LiquidityVaultPda>,
    /// Created and initialized as a share-token mint (authority = reserve) in the handler.
    #[account(mut, seeds(reserve))]
    pub share_mint: Pda<UncheckedAccount, ShareMintPda>,
    // Bound to this market's feed for this mint (seeds: market + mint).
    #[account(seeds(lending_market, liquidity_mint, bump = price_feed.bump()))]
    pub price_feed: Pda<Account<PriceFeed>>,
    pub token_program: Program<Token>,
    pub system_program: Program<SystemProgram>,
}

impl InitializeReserve {
    #[inline(always)]
    #[allow(clippy::too_many_arguments)]
    pub fn run(
        &mut self,
        loan_to_value_bps: u16,
        liquidation_threshold_bps: u16,
        liquidation_bonus_bps: u16,
        close_factor_bps: u16,
        reserve_factor_bps: u16,
        optimal_utilization_bps: u16,
        min_borrow_rate_bps: u16,
        optimal_borrow_rate_bps: u16,
        max_borrow_rate_bps: u16,
        max_confidence_bps: u16,
    ) -> Result<()> {
        validate_config(
            loan_to_value_bps,
            liquidation_threshold_bps,
            liquidation_bonus_bps,
            close_factor_bps,
            reserve_factor_bps,
            optimal_utilization_bps,
            min_borrow_rate_bps,
            optimal_borrow_rate_bps,
            max_borrow_rate_bps,
            max_confidence_bps,
        )?;

        let reserve_address = *self.reserve.address();
        let decimals = self.liquidity_mint.decimals();
        // No `Sysvar<Rent>` account is passed, so the rent is read with the
        // syscall.
        let rent = RentSource::new(None);

        // Create the program-owned liquidity vault PDA, then initialize it as a
        // token account whose authority is the reserve PDA.
        let vault_signer =
            LiquidityVaultPda::seeds(&reserve_address).with_bump(self.liquidity_vault.bump());
        system::create(
            &self.system_program,
            &self.owner,
            &mut self.liquidity_vault,
            TOKEN_ACCOUNT_SPACE as usize,
            &Token::ID,
            Some(&vault_signer),
            &rent,
        )?;
        initialize_account3(
            &self.token_program,
            &mut self.liquidity_vault,
            &self.liquidity_mint,
            &reserve_address,
        )
        .invoke()?;

        // Create the share-token mint PDA (authority = reserve, same decimals).
        let mint_signer = ShareMintPda::seeds(&reserve_address).with_bump(self.share_mint.bump());
        system::create(
            &self.system_program,
            &self.owner,
            &mut self.share_mint,
            MINT_SPACE as usize,
            &Token::ID,
            Some(&mint_signer),
            &rent,
        )?;
        initialize_mint2(
            &self.token_program,
            &mut self.share_mint,
            decimals,
            &reserve_address,
        )
        .invoke()?;

        let (slot, timestamp) = now()?;
        let bump = self.reserve.bump();
        self.reserve.set_inner(&Reserve {
            lending_market: *self.lending_market.address(),
            liquidity_mint: *self.liquidity_mint.address(),
            liquidity_vault: *self.liquidity_vault.address(),
            share_mint: *self.share_mint.address(),
            price_feed: *self.price_feed.address(),
            available_liquidity: 0,
            share_mint_supply: 0,
            accumulated_program_fees: 0,
            borrowed_principal: 0,
            borrow_accumulation_factor: FIXED_POINT_SCALE,
            last_update_slot: slot,
            last_accrual_timestamp: timestamp,
            liquidity_decimals: decimals,
            loan_to_value_bps,
            liquidation_threshold_bps,
            liquidation_bonus_bps,
            close_factor_bps,
            reserve_factor_bps,
            optimal_utilization_bps,
            min_borrow_rate_bps,
            optimal_borrow_rate_bps,
            max_borrow_rate_bps,
            max_confidence_bps,
            bump,
        })
    }
}

// ---------------------------------------------------------------------------
// set_price (oracle stand-in for tests)
// ---------------------------------------------------------------------------

#[derive(Accounts)]
pub struct SetPrice {
    #[account(mut)]
    pub owner: Signer,
    // Only the market's owner may publish its prices.
    #[account(check(LendingMarket::owner_of(&lending_market) == owner.address() @ Error::HasOne))]
    pub lending_market: Account<LendingMarket>,
    // Seeded by (market, mint) — scoped to the market, not to any individual.
    #[account(init(payer = owner, idempotent), seeds(lending_market, mint))]
    pub price_feed: Pda<Account<PriceFeed>>,
    pub mint: InterfaceAccount<Mint>,
    pub system_program: Program<SystemProgram>,
}

impl SetPrice {
    #[inline(always)]
    pub fn run(&mut self, price_mantissa: i128, exponent: i32, confidence: u64) -> Result<()> {
        // Prices are stamped with the slot: freshness is counted in slots.
        let (slot, _) = now()?;
        let bump = self.price_feed.bump();
        self.price_feed.set_inner(&PriceFeed {
            market: *self.lending_market.address(),
            mint: *self.mint.address(),
            price_mantissa,
            exponent,
            confidence,
            last_updated_slot: slot,
            bump,
        })
    }
}

// ---------------------------------------------------------------------------
// collect_program_fees
// ---------------------------------------------------------------------------

#[derive(Accounts)]
pub struct CollectProgramFees {
    #[account(mut)]
    pub owner: Signer,
    #[account(check(LendingMarket::owner_of(&lending_market) == owner.address() @ Error::HasOne))]
    pub lending_market: Account<LendingMarket>,
    #[account(
        mut,
        has_one(lending_market),
        has_one(liquidity_mint),
        has_one(liquidity_vault)
    )]
    pub reserve: Account<Reserve>,
    pub liquidity_mint: InterfaceAccount<Mint>,
    #[account(mut)]
    pub liquidity_vault: InterfaceAccount<TokenAccount>,
    #[account(mut)]
    pub owner_liquidity: InterfaceAccount<TokenAccount>,
    pub token_program: Program<Token>,
}

impl CollectProgramFees {
    /// Pay the reserve's accrued program fees to the market owner. This is how
    /// the owner earns: `reserve_factor_bps` of every interest accrual is set
    /// aside in `accumulated_program_fees`, and this withdraws it — capped by
    /// the liquidity currently sitting in the vault.
    #[inline(always)]
    pub fn run(&mut self) -> Result<()> {
        let (slot, timestamp) = now()?;
        let mut reserve = snapshot_reserve(&self.reserve)?;
        accrue(&mut reserve, slot, timestamp)?;

        let amount = reserve
            .accumulated_program_fees
            .min(reserve.available_liquidity);
        require!(amount > 0, LendingError::NothingToCollect);
        reserve.accumulated_program_fees = reserve
            .accumulated_program_fees
            .checked_sub(amount)
            .ok_or(LendingError::MathOverflow)?;
        reserve.available_liquidity = reserve
            .available_liquidity
            .checked_sub(amount)
            .ok_or(LendingError::MathOverflow)?;

        let decimals = reserve.liquidity_decimals;
        let seeds = Reserve::seeds(&reserve.lending_market, &reserve.liquidity_mint)
            .with_bump(reserve.bump);
        self.reserve.set_inner(&reserve)?;

        transfer_checked(
            &self.token_program,
            &mut self.liquidity_vault,
            &self.liquidity_mint,
            &mut self.owner_liquidity,
            &self.reserve,
            amount,
            decimals,
        )
        .invoke_signed(&seeds)
    }
}
