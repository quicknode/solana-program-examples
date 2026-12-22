use {crate::state::User, quasar_lang::prelude::*};

/// Accounts for creating a new user. `init` creates the account at its
/// capacity; after the handler its length follows the name, and the user
/// gets back the rent the unused room held.
#[derive(Accounts)]
pub struct CreateUserAccountConstraints {
    #[account(mut)]
    pub user: Signer,
    #[account(init(payer = user), seeds(user))]
    pub user_account: Pda<Account<User>>,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
pub fn handle_create_user(accounts: &mut CreateUserAccountConstraints, name: &str) -> Result<()> {
    let user_address = *accounts.user.address();
    let user_account = &mut accounts.user_account;
    let bump = user_account.bump();
    user_account.set_bump(bump)?;
    user_account.set_user(user_address)?;
    user_account.set_name(name)?;
    Ok(())
}
