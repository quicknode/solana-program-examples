use anchor_lang::prelude::*;

#[error_code]
pub enum ErrorCode {
    #[msg("Invalid price provided")]
    InvalidPrice,

    #[msg("Order not found")]
    OrderNotFound,

    #[msg("Market is currently paused")]
    MarketPaused,

    #[msg("Unauthorized action")]
    Unauthorized,

    #[msg("Order book is full")]
    OrderBookFull,

    #[msg("MarketUser has too many open orders")]
    TooManyOpenOrders,

    #[msg("Price does not align with tick size")]
    InvalidTickSize,

    #[msg("Base lot size must be greater than zero")]
    InvalidBaseLotSize,

    #[msg("Quote lot size must be greater than zero")]
    InvalidQuoteLotSize,

    #[msg("Quantity is below minimum order size")]
    BelowMinOrderSize,

    #[msg("Order is not cancellable in current status")]
    OrderNotCancellable,

    #[msg("Numerical overflow occurred")]
    NumericalOverflow,

    #[msg("Fee basis points out of range")]
    InvalidFeeBasisPoints,

    #[msg("Fee vault does not match the market's fee vault")]
    InvalidFeeVault,

    #[msg("Base vault does not match the market's base vault")]
    InvalidBaseVault,

    #[msg("Quote vault does not match the market's quote vault")]
    InvalidQuoteVault,

    #[msg("Base mint does not match the market's base mint")]
    InvalidBaseMint,

    #[msg("Quote mint does not match the market's quote mint")]
    InvalidQuoteMint,

    #[msg("Maker account provided does not correspond to a resting order on the book")]
    MakerAccountMismatch,

    #[msg("Not enough maker accounts supplied to cross the incoming order")]
    MissingMakerAccounts,

    #[msg("Maker order and maker MarketUser owner mismatch")]
    MakerOwnerMismatch,

    #[msg("Only the market authority can withdraw fees, pause the market, or resume it")]
    NotMarketAuthority,

    #[msg("Order book account does not match the market's order book")]
    InvalidOrderBook,

    #[msg(
        "Book side is full: pass the worst resting order and its owner's MarketUser to evict it"
    )]
    MissingEvictedAccounts,

    #[msg("Evicted order provided is not the worst resting order on the full side")]
    EvictedAccountMismatch,

    #[msg("Order is still open or partially filled: cancel it before closing its account")]
    OrderNotClosable,

    #[msg("MarketUser still has open orders or an unsettled balance")]
    MarketUserNotClosable,

    // Returned by `initialize_market` when the base or quote token has the
    // Token Extensions transfer fee extension. The market records the amounts
    // sent, and a transfer fee would leave its vaults holding less than that.
    #[msg("Tokens with a transfer fee are not supported")]
    TransferFeeNotSupported,

    // Returned by `initialize_market` when the signer is not the program's
    // upgrade authority, the only wallet that may create a market.
    #[msg("Only the program's upgrade authority can create a market")]
    NotUpgradeAuthority,
}
