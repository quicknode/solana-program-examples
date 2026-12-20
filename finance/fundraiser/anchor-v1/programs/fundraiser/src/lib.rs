use anchor_lang::prelude::*;

declare_id!("Eoiuq1dXvHxh6dLx3wh9gj8kSAUpga11krTrbfF5XYsC");

mod constants;
mod error;
mod instructions;
mod state;
mod transfer_fee;

pub use constants::*;
pub use error::*;
use instructions::*;

#[program]
pub mod fundraiser {
    use super::*;

    pub fn initialize_fundraiser(
        mut context: Context<InitializeFundraiserAccountConstraints>,
        amount: u64,
        duration: u16,
    ) -> Result<()> {
        handle_initialize_fundraiser(&mut context.accounts, amount, duration, &context.bumps)?;

        Ok(())
    }

    pub fn contribute(
        mut context: Context<ContributeAccountConstraints>,
        amount: u64,
    ) -> Result<()> {
        handle_contribute(&mut context.accounts, amount, &context.bumps)?;

        Ok(())
    }

    pub fn check_contributions(
        mut context: Context<CheckContributionsAccountConstraints>,
    ) -> Result<()> {
        handle_check_contributions(&mut context.accounts)?;

        Ok(())
    }

    pub fn refund(mut context: Context<RefundAccountConstraints>) -> Result<()> {
        handle_refund(&mut context.accounts)?;

        Ok(())
    }

    pub fn close_fundraiser(mut context: Context<CloseFundraiserAccountConstraints>) -> Result<()> {
        handle_close_fundraiser(&mut context.accounts)?;

        Ok(())
    }

    pub fn close_contribution(
        mut context: Context<CloseContributionAccountConstraints>,
    ) -> Result<()> {
        handle_close_contribution(&mut context.accounts)?;

        Ok(())
    }
}
