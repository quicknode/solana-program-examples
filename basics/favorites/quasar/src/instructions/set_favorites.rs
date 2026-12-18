use {crate::state::Favorites, quasar_lang::prelude::*};

/// Accounts for setting user favourites. Uses an idempotent `init` so the
/// same instruction can create or update the favourites PDA. Its payer also
/// keeps the account's length and rent-exempt balance in step with the
/// color's length after each write.
#[derive(Accounts)]
pub struct SetFavoritesAccountConstraints {
    #[account(mut)]
    pub user: Signer,
    #[account(init(payer = user, idempotent), seeds(user))]
    pub favorites: Pda<Account<Favorites>>,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
pub fn handle_set_favorites(
    accounts: &mut SetFavoritesAccountConstraints,
    number: u64,
    color: &str,
) -> Result<()> {
    accounts.favorites.set_number(number)?;
    accounts.favorites.set_color(color)?;
    Ok(())
}
