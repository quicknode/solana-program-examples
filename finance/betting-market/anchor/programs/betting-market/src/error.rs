use anchor_lang::prelude::*;

#[error_code]
pub enum BettingError {
    #[msg("Fee in basis points cannot exceed 10000 (100%)")]
    FeeTooHigh,
    #[msg("Only the admin may perform this action")]
    Unauthorized,
    #[msg("The event is not open for this action")]
    EventNotOpen,
    #[msg("The event has not been settled")]
    EventNotSettled,
    #[msg("The event has not been cancelled")]
    EventNotCancelled,
    #[msg("The winning outcome has no bets, so the event cannot be settled to it")]
    OutcomeHasNoBets,
    #[msg("The winning outcome index does not match the provided outcome account")]
    InvalidWinningOutcome,
    #[msg("This bet did not win, so there is nothing to claim")]
    NothingToClaim,
    #[msg("This bet won, so it must be closed via claim_winnings")]
    BetWon,
    #[msg("The bet amount must be greater than zero")]
    ZeroAmount,
    #[msg("Arithmetic overflow")]
    MathOverflow,
    #[msg("Outcomes can only be added, and betting opened, while the event is a draft")]
    EventNotDraft,
    #[msg("The event description is too long")]
    DescriptionTooLong,
    #[msg("The outcome label is too long")]
    LabelTooLong,
    #[msg("An event needs at least two outcomes before betting opens")]
    NotEnoughOutcomes,
    #[msg("The betting close time must be in the future")]
    CloseTimeInPast,
    #[msg("Betting on this event has closed")]
    BettingClosed,
    #[msg("Betting on this event is still open, so it cannot be settled yet")]
    BettingStillOpen,
    #[msg("The event has not been settled or cancelled, so its accounts cannot be closed yet")]
    EventNotFinished,
    #[msg("Bet accounts are still open, so closing now would strand their claims")]
    BetsStillOpen,
    #[msg("Outcome accounts are still open, so the event cannot be closed yet")]
    OutcomesStillOpen,
    // Returned by `initialize_config` when the stake token has the Token
    // Extensions transfer fee extension. Each event records the amounts
    // staked, and a transfer fee would leave its vault holding less than that.
    #[msg("Tokens with a transfer fee are not supported")]
    TransferFeeNotSupported,
    // Returned by `initialize_config` when the signer is not the program's
    // upgrade authority.
    #[msg("Only the program's upgrade authority can create the config")]
    NotUpgradeAuthority,
}
