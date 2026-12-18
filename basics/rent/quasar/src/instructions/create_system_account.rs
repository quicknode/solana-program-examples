use {
    quasar_lang::{pda::SignerSeeds, prelude::*, system, sysvar::RentSource},
    solana_msg::sol_log,
};

/// Accounts for creating a system account sized for address data.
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
    name: &str,
    address: &str,
) -> Result<()> {
    // Calculate space needed for the serialised AddressData:
    // borsh-style: 4-byte length prefix + bytes for each String field.
    let space = 4 + name.len() + 4 + address.len();

    sol_log("Program invoked. Creating a system account...");

    // `system::create` reads the rent sysvar and funds the new account with
    // the rent-exempt minimum for `space` bytes.
    let system_program_address = Address::default();
    system::create(
        &accounts.system_program,
        &accounts.payer,
        &mut accounts.new_account,
        space,
        &system_program_address,
        None::<&SignerSeeds<'_, 0>>,
        &RentSource::new(None),
    )?;

    sol_log("Account created successfully.");
    Ok(())
}
