use {crate::state::RentVaultConfig, quasar_lang::prelude::*};

/// PDA seed marker for the rent-vault account, which holds no data and so
/// is no account kind: `Pda<UncheckedAccount, RentVault>` checks its address.
#[derive(Seeds)]
#[seeds(b"rent_vault")]
pub struct RentVault;

/// Accounts for funding the rent vault PDA.
/// Transfers lamports from the payer to the vault via system program CPI.
/// When lamports are sent to a new address, the system program creates
/// a system-owned account automatically.
#[derive(Accounts)]
pub struct InitRentVaultAccountConstraints {
    #[account(mut)]
    pub payer: Signer,
    #[account(mut, seeds)]
    pub rent_vault: Pda<UncheckedAccount, RentVault>,
    /// Records `payer` as the wallet that may spend from the vault. `init`
    /// fails if the account exists, so the vault is set up once.
    #[account(init(payer = payer), seeds())]
    pub rent_vault_config: Pda<Account<RentVaultConfig>>,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
pub fn handle_init_rent_vault(
    accounts: &mut InitRentVaultAccountConstraints,
    fund_lamports: u64,
) -> Result<()> {
    let config = &mut accounts.rent_vault_config;
    let bump = config.bump();
    config.set_inner(&RentVaultConfig {
        authority: *accounts.payer.address(),
        bump,
    })?;

    accounts
        .system_program
        .transfer(&mut accounts.payer, &mut accounts.rent_vault, fund_lamports)
        .invoke()
}
