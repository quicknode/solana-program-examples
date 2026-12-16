use anchor_lang::prelude::*;

use crate::Message;

#[derive(Accounts)]
#[instruction(input: String)]
pub struct UpdateAccountConstraints<'info> {
    /// The wallet stored on the message account. It pays for growth and
    /// receives the rent freed when the message shrinks.
    #[account(mut)]
    pub authority: Signer<'info>,

    #[account(
        mut,
        has_one = authority,
        realloc = Message::required_space(input.len()),
        realloc::payer = authority,
        realloc::zero = true,
    )]
    pub message_account: Account<'info, Message>,
    pub system_program: Program<'info, System>,
}

pub fn handler(context: Context<UpdateAccountConstraints>, input: String) -> Result<()> {
    context.accounts.message_account.message = input;
    Ok(())
}
