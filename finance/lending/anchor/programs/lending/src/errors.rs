use anchor_lang::prelude::*;

#[error_code]
pub enum LendingError {
    #[msg("Arithmetic operation overflowed")]
    MathOverflow,
    #[msg("Reserve config has an invalid value")]
    InvalidConfig,
    #[msg("Amount must be greater than zero")]
    ZeroAmount,
    #[msg("Deposit is too small to mint any share tokens")]
    DepositTooSmall,
    #[msg("Reserve does not have enough available liquidity")]
    InsufficientReserveLiquidity,
    #[msg("Reserve must be refreshed in this same transaction before use")]
    ReserveStale,
    #[msg("Obligation must be refreshed in this same transaction before use")]
    ObligationStale,
    #[msg("Price feed has not been updated recently enough")]
    StalePriceFeed,
    #[msg("Price feed is stale: it predates the last cluster restart")]
    PricePredatesRestart,
    #[msg("Price feed reported a non-positive price")]
    InvalidOraclePrice,
    #[msg("Price feed is too uncertain to value against: its confidence band exceeds the reserve's limit")]
    OracleConfidenceTooWide,
    #[msg("Borrow would exceed the obligation's allowed borrow value")]
    BorrowTooLarge,
    #[msg("Withdraw would leave the obligation undercollateralized")]
    WithdrawTooLarge,
    #[msg("Obligation is healthy and cannot be liquidated")]
    ObligationHealthy,
    #[msg("Obligation already uses the maximum number of reserves")]
    TooManyReserves,
    #[msg("Reserve is not part of this obligation")]
    ReserveNotFound,
    #[msg("A refresh account did not match the obligation's stored reserves")]
    InvalidObligationAccount,
    #[msg("Reserve belongs to a different lending market than the obligation")]
    MarketMismatch,
    #[msg("Repay amount would seize more collateral than the obligation holds")]
    LiquidationTooLarge,
    #[msg("No program fees are available to collect")]
    NothingToCollect,
    #[msg("Obligation still holds collateral or debt and cannot be closed")]
    ObligationNotEmpty,
    #[msg("Borrow rate is above the program's ceiling of 30,000 bps (300% a year)")]
    BorrowRateAboveCeiling,
    #[msg("A config update may not lower a reserve's liquidation threshold")]
    RiskLimitLowered,
    #[msg("Liquidation threshold is too high for the collateral to pay the liquidation bonus")]
    LiquidationBonusUnpayable,
    #[msg("Obligation cannot borrow from a reserve it also posts as collateral")]
    ReserveIsBothCollateralAndBorrow,
}
