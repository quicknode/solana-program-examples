// v2's `#[derive(Accounts)]` binds the `#[instruction(...)]` args in more
// than one generated item, and only the one evaluating the constraints below
// reads them, so the binding looks unused to rustc even though `space` uses it.
#![allow(unused_variables)]

use anchor_lang::prelude::*;

use crate::Message;

#[derive(Accounts)]
#[instruction(input: String)]
pub struct UpdateAccountConstraints {
    /// The wallet stored on the message account. It pays for growth and
    /// receives the rent freed when the message shrinks.
    #[account(mut)]
    pub authority: Signer,

    #[account(
        mut,
        has_one = authority,
        realloc = Message::required_space(input.len()),
        realloc_payer = authority,
        realloc_zero = true,
    )]
    pub message_account: BorshAccount<Message>,
    pub system_program: Program<System>,
}

pub fn handler(context: &mut Context<UpdateAccountConstraints>, input: String) -> Result<()> {
    context.accounts.message_account.message = input;
    Ok(())
}
