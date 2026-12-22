use {
    crate::{
        constants::BASIS_POINTS_DENOMINATOR,
        instructions::shared::{err, error},
        state::{Market, MarketInner},
        BaseVaultPda, QuoteVaultPda,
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
pub struct InitializeMarket {
    /// Pays the rent, becomes the market's operator, and must be the
    /// program's upgrade authority.
    #[account(mut)]
    pub operator: Signer,
    /// This program's `ProgramData` account, which the loader keeps at the
    /// address derived from the program's address. It stores the program's
    /// upgrade authority.
    pub program_data: UncheckedAccount,
    // One market per pair: the deployment IS the firm. A real prop AMM is a
    // closed program deployed by the market-making firm itself.
    #[account(
        mut,
        init,
        payer = operator,
        address = Market::seeds(base_mint.address(), quote_mint.address()),
    )]
    pub market: Account<Market>,
    pub base_mint: Account<Mint>,
    pub quote_mint: Account<Mint>,
    /// CHECK: its key and its owning program are stored on the market; every
    /// read requires that owner and validates layout, scale, freshness, and
    /// confidence.
    pub oracle_feed: UncheckedAccount,
    // The market account itself is the token authority of both vaults and
    // signs their outgoing transfers with its own seeds, so no separate
    // signing account is needed.
    #[account(
        mut,
        init(idempotent),
        payer = operator,
        address = BaseVaultPda::seeds(market.address()),
        token(mint = base_mint, authority = market, token_program = token_program),
    )]
    pub base_vault: Account<Token>,
    #[account(
        mut,
        init(idempotent),
        payer = operator,
        address = QuoteVaultPda::seeds(market.address()),
        token(mint = quote_mint, authority = market, token_program = token_program),
    )]
    pub quote_vault: Account<Token>,
    pub token_program: Program<TokenProgram>,
    pub system_program: Program<SystemProgram>,
    pub rent: Sysvar<Rent>,
}

#[inline(always)]
pub fn handle_initialize_market(
    accounts: &mut InitializeMarket,
    oracle_scale: u32,
    spread_bps: u16,
    max_confidence_bps: u16,
    bumps: &InitializeMarketBumps,
) -> Result<(), ProgramError> {
    // Only the wallet that can upgrade the program may create a market. There
    // is one market per token pair and its creator becomes the operator, who
    // sets the spread, picks the oracle feed and owns the inventory. That
    // wallet already controls the program's code, so this trusts nobody new.
    // Without this check the first wallet to call would become the operator
    // for the pair and choose its parameters.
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
    let operator_address = accounts.operator.to_account_view().address();
    if program_data.len() < UPGRADE_AUTHORITY_END
        || program_data[..PROGRAM_DATA_TAG.len()] != PROGRAM_DATA_TAG
        || program_data[HAS_UPGRADE_AUTHORITY_OFFSET] != 1
        || &program_data[UPGRADE_AUTHORITY_OFFSET..UPGRADE_AUTHORITY_END]
            != operator_address.as_ref()
    {
        return Err(err(error::NOT_UPGRADE_AUTHORITY));
    }
    drop(program_data);

    let denominator = BASIS_POINTS_DENOMINATOR as u16;
    // A market quoting the same token against itself prices nothing.
    if accounts.base_mint.address() == accounts.quote_mint.address() {
        return Err(err(error::INVALID_PARAMETER));
    }
    // Zero spread quotes the oracle price for free while paying adverse
    // selection on every fill; at or above 100% the bid stops meaning anything.
    if spread_bps == 0 || spread_bps >= denominator {
        return Err(err(error::INVALID_PARAMETER));
    }
    // Zero would reject every real feed; above 100% is meaningless.
    if max_confidence_bps == 0 || max_confidence_bps >= denominator {
        return Err(err(error::INVALID_PARAMETER));
    }

    let base_decimals = accounts.base_mint.decimals();
    let quote_decimals = accounts.quote_mint.decimals();
    accounts.market.set_inner(MarketInner {
        operator: *accounts.operator.address(),
        base_mint: *accounts.base_mint.address(),
        quote_mint: *accounts.quote_mint.address(),
        oracle_feed: *accounts.oracle_feed.address(),
        price_feed_program: *accounts.oracle_feed.to_account_view().owner(),
        base_vault: *accounts.base_vault.address(),
        quote_vault: *accounts.quote_vault.address(),
        oracle_scale,
        base_decimals,
        quote_decimals,
        spread_bps,
        max_confidence_bps,
        paused: 0,
        bump: bumps.market,
    });
    Ok(())
}
