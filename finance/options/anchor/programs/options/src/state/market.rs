use anchor_lang::prelude::*;

/// One options venue: every option written here is on the same underlying
/// token, exercised in the same quote token, and collateralized in one of the
/// two vaults.
///
/// The vaults hold other people's money (writers' collateral, and the strike
/// payments holders make at exercise), so the two `*_owed` fields say how
/// much of each vault the market owes and to whom it is owed in aggregate.
/// Every handler that moves tokens asserts, after its own arithmetic, that
/// each vault still covers what the market owes.
#[account(borsh)]
#[derive(InitSpace)]
pub struct Market {
    /// The wallet that created the market. It operates the venue and collects
    /// the fee on every premium, and it cannot touch collateral or strike
    /// payments: no handler moves either to the admin. No instruction changes
    /// it, and it is one of the seeds of the market's address.
    pub admin: Address,

    /// The number the admin chose when creating the market. It is one of the
    /// seeds of the market's address, so one admin can run several markets
    /// for the same pair of tokens, each with its own fee.
    pub market_id: u64,

    /// The asset the options are written on (NVDAx in the walkthrough).
    pub underlying_mint: Address,

    /// The asset premiums are paid in and strikes are settled in (USDC).
    pub quote_mint: Address,

    pub underlying_vault: Address,

    pub quote_vault: Address,

    /// Underlying minor units the vault owes: call writers' collateral, plus
    /// put holders' deliveries awaiting the writer's `collect_proceeds`.
    pub underlying_owed: u64,

    /// Quote minor units the vault owes: put writers' collateral, plus call
    /// holders' strike payments awaiting the writer's `collect_proceeds`.
    pub quote_owed: u64,

    /// Quote minor units held in the quote vault for the admin, accrued from
    /// the fee on each premium and swept by `collect_fees`.
    pub fees_owed: u64,

    /// Fee charged on each premium, in basis points. The venue's revenue.
    pub fee_bps: u16,

    /// Bump of this account's own PDA. The market is the token authority of
    /// both vaults and signs every transfer out of them with its seeds, so the
    /// bump is stored to save re-deriving it on each CPI.
    pub bump: u8,
}
