use {quasar_lang::prelude::*, quasar_spl::prelude::*, solana_msg::sol_log};

/// Accounts for minting tokens to a recipient's token account.
#[derive(Accounts)]
pub struct MintTokenAccountConstraints {
    #[account(mut)]
    pub mint_authority: Signer,
    pub recipient: UncheckedAccount,
    #[account(mut)]
    pub mint_account: InterfaceAccount<Mint>,
    /// The recipient's token account, created if it does not exist yet. It
    /// signs so it can be created at its address.
    #[account(
        init(payer = mint_authority, idempotent),
        token(mint = mint_account, authority = recipient),
    )]
    pub associated_token_account: InterfaceAccount<TokenAccount>,
    pub token_program: Program<Token>,
    pub system_program: Program<SystemProgram>,
}

/// Mints `amount` tokens to the recipient's token account.
///
/// `amount` is in minor units (the raw integer the token program operates
/// on). Clients convert from major units, e.g. 1 token with 9 decimals is
/// `1 * 10u64.pow(9)` minor units.
#[inline(always)]
pub fn handle_mint_token(accounts: &mut MintTokenAccountConstraints, amount: u64) -> Result<()> {
    sol_log("Minting tokens to associated token account...");

    token::mint_to(
        &accounts.token_program,
        &mut accounts.mint_account,
        &mut accounts.associated_token_account,
        &accounts.mint_authority,
        amount,
    )
    .invoke()?;

    sol_log("Token minted successfully.");
    Ok(())
}
