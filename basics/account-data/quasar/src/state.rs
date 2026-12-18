use quasar_lang::prelude::*;

/// Onchain address info account with dynamic string fields.
/// Note: Quasar requires all fixed-size fields to precede dynamic (String/Vec) fields.
#[account(discriminator = 1)]
#[seeds(b"address_info", payer: Address)]
pub struct AddressInfo {
    pub house_number: u8,
    #[max_len(50)]
    pub name: String,
    #[max_len(50)]
    pub street: String,
    #[max_len(50)]
    pub city: String,
}
