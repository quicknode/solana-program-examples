use {crate::state::PageVisits, quasar_lang::prelude::*};

/// Accounts for creating a new page visits counter.
/// The counter is derived as a PDA from ["page_visits", payer] seeds.
#[derive(Accounts)]
pub struct CreatePageVisitsAccountConstraints {
    #[account(mut)]
    pub payer: Signer,
    #[account(init(payer = payer), seeds(payer))]
    pub page_visits: Pda<Account<PageVisits>>,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
pub fn handle_create_page_visits(accounts: &mut CreatePageVisitsAccountConstraints) -> Result<()> {
    accounts
        .page_visits
        .set_inner(&PageVisits { page_visits: 0 })
}
