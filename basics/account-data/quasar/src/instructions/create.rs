use {crate::state::AddressInfo, quasar_lang::prelude::*};

/// Accounts for creating a new address info account. `init` creates it at
/// its capacity; after the handler its length follows the strings it holds,
/// and the payer gets back the rent the unused room held.
#[derive(Accounts)]
pub struct CreateAddressInfoAccountConstraints {
    #[account(mut)]
    pub payer: Signer,
    #[account(init(payer = payer), seeds(payer))]
    pub address_info: Pda<Account<AddressInfo>>,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
pub fn handle_create_address_info(
    accounts: &mut CreateAddressInfoAccountConstraints,
    name: &str,
    house_number: u8,
    street: &str,
    city: &str,
) -> Result<()> {
    let address_info = &mut accounts.address_info;
    address_info.set_house_number(house_number)?;
    address_info.set_name(name)?;
    address_info.set_street(street)?;
    address_info.set_city(city)?;
    Ok(())
}
