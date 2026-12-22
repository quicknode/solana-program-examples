use {
    crate::{
        constants::BASIS_POINTS_DENOMINATOR,
        errors::OptionsError,
        state::{Market, MarketInner, QuoteVaultPda, UnderlyingVaultPda},
    },
    quasar_lang::prelude::*,
    quasar_spl::prelude::*,
};

/// The loader that owns every upgradeable program and its `ProgramData`
/// account.
const UPGRADEABLE_LOADER_ID: Address = address!("BPFLoaderUpgradeab1e11111111111111111111111");

/// Layout of a `ProgramData` account: a 4-byte tag, the 8-byte slot of the
/// last deploy, a 1-byte flag saying whether there is an upgrade authority,
/// then the authority's 32-byte address.
const PROGRAM_DATA_TAG: [u8; 4] = [3, 0, 0, 0];
const HAS_UPGRADE_AUTHORITY_OFFSET: usize = 12;
const UPGRADE_AUTHORITY_OFFSET: usize = 13;
const UPGRADE_AUTHORITY_END: usize = UPGRADE_AUTHORITY_OFFSET + 32;

#[derive(Accounts)]
pub struct InitializeMarketAccountConstraints {
    /// Pays the rent, becomes the market's admin and must be the program's
    /// upgrade authority.
    #[account(mut)]
    pub admin: Signer,
    // One venue per pair, so every option on NVDAx settled in USDC shares the
    // two vaults and the one fee schedule.
    #[account(
        mut,
        init,
        payer = admin,
        address = Market::seeds(underlying_mint.address(), quote_mint.address()),
    )]
    pub market: Account<Market>,
    pub underlying_mint: Account<Mint>,
    pub quote_mint: Account<Mint>,
    // The market account is the token authority of both vaults: it signs
    // every transfer out of them with its own PDA seeds.
    #[account(
        mut,
        init(idempotent),
        payer = admin,
        address = UnderlyingVaultPda::seeds(market.address()),
        token(mint = underlying_mint, authority = market, token_program = token_program),
    )]
    pub underlying_vault: Account<Token>,
    #[account(
        mut,
        init(idempotent),
        payer = admin,
        address = QuoteVaultPda::seeds(market.address()),
        token(mint = quote_mint, authority = market, token_program = token_program),
    )]
    pub quote_vault: Account<Token>,
    /// This program's `ProgramData` account, which the loader keeps at the
    /// address derived from the program's address. It stores the program's
    /// upgrade authority.
    pub program_data: UncheckedAccount,
    pub token_program: Program<TokenProgram>,
    pub system_program: Program<SystemProgram>,
    pub rent: Sysvar<Rent>,
}

#[inline(always)]
pub fn handle_initialize_market(
    accounts: &mut InitializeMarketAccountConstraints,
    fee_bps: u16,
    bumps: &InitializeMarketAccountConstraintsBumps,
) -> Result<(), ProgramError> {
    // There is one market per pair of tokens, and it can only be created
    // once. It names the admin, who collects the fees, and fixes the fee
    // taken from every premium. Only the wallet that can upgrade the program
    // may create it: that wallet already controls the program's code, so
    // this trusts nobody new. Without this check the first wallet to call
    // would choose the admin and the fee for the pair.
    let (program_data_pda, _) =
        quasar_lang::pda::try_find_program_address(&[crate::ID.as_ref()], &UPGRADEABLE_LOADER_ID)?;
    let program_data_view = accounts.program_data.to_account_view();
    if program_data_view.address() != &program_data_pda {
        return Err(ProgramError::InvalidSeeds);
    }
    if !program_data_view.owned_by(&UPGRADEABLE_LOADER_ID) {
        return Err(ProgramError::IllegalOwner);
    }
    let program_data = program_data_view.try_borrow()?;
    let admin_address = accounts.admin.to_account_view().address();
    if program_data.len() < UPGRADE_AUTHORITY_END
        || program_data[..PROGRAM_DATA_TAG.len()] != PROGRAM_DATA_TAG
        || program_data[HAS_UPGRADE_AUTHORITY_OFFSET] != 1
        || &program_data[UPGRADE_AUTHORITY_OFFSET..UPGRADE_AUTHORITY_END] != admin_address.as_ref()
    {
        return Err(OptionsError::NotUpgradeAuthority.into());
    }
    drop(program_data);

    // Options on a token settled in the same token are meaningless.
    require!(
        accounts.underlying_mint.address() != accounts.quote_mint.address(),
        OptionsError::InvalidParameter
    );
    // A fee of 100% or more would leave the writer nothing from a sale. Zero
    // is allowed: a venue run at cost is a valid choice.
    require!(
        fee_bps < BASIS_POINTS_DENOMINATOR as u16,
        OptionsError::InvalidParameter
    );

    accounts.market.set_inner(MarketInner {
        admin: *accounts.admin.address(),
        underlying_mint: *accounts.underlying_mint.address(),
        quote_mint: *accounts.quote_mint.address(),
        underlying_vault: *accounts.underlying_vault.address(),
        quote_vault: *accounts.quote_vault.address(),
        underlying_owed: 0,
        quote_owed: 0,
        fees_owed: 0,
        fee_bps,
        bump: bumps.market,
    });
    Ok(())
}
