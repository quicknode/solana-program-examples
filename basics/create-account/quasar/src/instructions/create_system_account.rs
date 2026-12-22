use quasar_lang::{pda::SignerSeeds, prelude::*, system, sysvar::RentSource};

/// Accounts for creating a new system-owned account.
/// Both payer and new_account must sign the transaction.
#[derive(Accounts)]
pub struct CreateSystemAccountAccountConstraints {
    #[account(mut)]
    pub payer: Signer,
    #[account(mut)]
    pub new_account: Signer,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
pub fn handle_create_system_account(
    accounts: &mut CreateSystemAccountAccountConstraints,
) -> Result<()> {
    let system_program_address = Address::default();
    // `system::create` reads the rent sysvar and funds the new account with
    // the rent-exempt minimum for zero bytes of data.
    system::create(
        &accounts.system_program,
        &accounts.payer,
        &mut accounts.new_account,
        0,
        &system_program_address,
        None::<&SignerSeeds<'_, 0>>,
        &RentSource::new(None),
    )
}
