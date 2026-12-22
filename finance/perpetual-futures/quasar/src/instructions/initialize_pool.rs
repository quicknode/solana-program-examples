use {
    crate::{
        constants::{BASIS_POINTS_DENOMINATOR, MAX_FUNDING_RATE_PER_SECOND},
        instructions::shared::{err, error, read_feed_price},
        state::{Pool, PoolInner},
        LpMintPda, VaultPda,
    },
    quasar_lang::{prelude::*, sysvars::clock::Clock},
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
pub struct InitializePool {
    /// Pays the rent, becomes the pool's authority, and must be the
    /// program's upgrade authority.
    #[account(mut)]
    pub authority: Signer,
    #[account(
        mut,
        init,
        payer = authority,
        address = Pool::seeds(collateral_mint.address(), oracle_feed.address()),
    )]
    pub pool: Account<Pool>,
    pub collateral_mint: Account<Mint>,
    /// CHECK: its key and its owning program are stored on the pool; every
    /// read, including the one here that seeds the average price, requires
    /// that owner and validates layout, scale, freshness.
    pub oracle_feed: UncheckedAccount,
    /// Liquidity-provider share mint; the pool account is its mint authority.
    #[account(
        mut,
        init,
        payer = authority,
        address = LpMintPda::seeds(pool.address()),
        mint(decimals = 6, authority = pool, freeze_authority = None, token_program = token_program),
    )]
    pub lp_mint: Account<Mint>,
    /// Custody vault for all collateral; the pool account owns it.
    #[account(
        mut,
        init(idempotent),
        payer = authority,
        address = VaultPda::seeds(pool.address()),
        token(mint = collateral_mint, authority = pool, token_program = token_program),
    )]
    pub custody_vault: Account<Token>,
    /// This program's `ProgramData` account, which the loader keeps at the
    /// address derived from the program's address. It stores the program's
    /// upgrade authority.
    pub program_data: UncheckedAccount,
    pub token_program: Program<TokenProgram>,
    pub system_program: Program<SystemProgram>,
    pub clock: Sysvar<Clock>,
    pub rent: Sysvar<Rent>,
}

#[inline(always)]
#[allow(clippy::too_many_arguments)]
pub fn handle_initialize_pool(
    accounts: &mut InitializePool,
    oracle_scale: u32,
    funding_rate_per_second: u64,
    open_fee_bps: u16,
    close_fee_bps: u16,
    initial_margin_bps: u16,
    maintenance_margin_bps: u16,
    liquidation_fee_bps: u16,
    max_confidence_bps: u16,
    max_price_deviation_bps: u16,
    insurance_fee_bps: u16,
    profit_warmup_slots: u64,
    bumps: &InitializePoolBumps,
) -> Result<(), ProgramError> {
    // A pool's address comes from its collateral token and oracle feed, so
    // there is one pool per pair, and its fees, margins and authority are
    // fixed when it is created. Only the wallet that can upgrade the program
    // may create a pool: that wallet already controls the program's code, so
    // this trusts nobody new. Without this check the first wallet to call
    // would choose those parameters for the pair.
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
    let authority_address = accounts.authority.to_account_view().address();
    if program_data.len() < UPGRADE_AUTHORITY_END
        || program_data[..PROGRAM_DATA_TAG.len()] != PROGRAM_DATA_TAG
        || program_data[HAS_UPGRADE_AUTHORITY_OFFSET] != 1
        || &program_data[UPGRADE_AUTHORITY_OFFSET..UPGRADE_AUTHORITY_END]
            != authority_address.as_ref()
    {
        return Err(err(error::NOT_UPGRADE_AUTHORITY));
    }
    drop(program_data);

    let denominator = BASIS_POINTS_DENOMINATOR as u16;
    // The rate never changes after this, so bounding it here bounds it for the
    // life of the pool.
    if funding_rate_per_second > MAX_FUNDING_RATE_PER_SECOND {
        return Err(err(error::INVALID_PARAMETER));
    }
    if open_fee_bps >= denominator
        || close_fee_bps >= denominator
        || liquidation_fee_bps >= denominator
    {
        return Err(err(error::INVALID_PARAMETER));
    }
    if maintenance_margin_bps == 0 || maintenance_margin_bps >= denominator {
        return Err(err(error::INVALID_PARAMETER));
    }
    // close_position deducts the close fee from equity and refuses a
    // non-positive payout, while liquidation only acts at or below the
    // maintenance margin. The margin must therefore exceed the close fee, or a
    // position could be stranded in between: too healthy to liquidate, too poor
    // to pay the fee to close.
    if maintenance_margin_bps <= close_fee_bps {
        return Err(err(error::INVALID_PARAMETER));
    }
    // A position must open with more margin than it is liquidated at, or it
    // could be liquidated in the same slot it opened. At most 100% of
    // notional: more than that would demand collateral above the position's
    // size.
    if initial_margin_bps <= maintenance_margin_bps {
        return Err(err(error::INITIAL_MARGIN_NOT_ABOVE_MAINTENANCE));
    }
    if initial_margin_bps > denominator {
        return Err(err(error::INVALID_PARAMETER));
    }
    if max_confidence_bps == 0 || max_confidence_bps >= denominator {
        return Err(err(error::INVALID_PARAMETER));
    }
    // At 10_000 every fee would go to the insurance fund and none to the
    // program.
    if insurance_fee_bps >= denominator {
        return Err(err(error::INVALID_PARAMETER));
    }
    // Zero would refuse every price move, however small. At 100% or more the
    // band could never refuse a fall, since the oracle price is always
    // positive.
    if max_price_deviation_bps == 0 || max_price_deviation_bps >= denominator {
        return Err(err(error::INVALID_PRICE_DEVIATION));
    }

    // Record the feed's owning program, and seed the average with a validated
    // oracle price, so the owner check and the band are in force from the
    // first trade.
    let price_feed_program = *accounts.oracle_feed.to_account_view().owner();
    let initial_price = read_feed_price(
        &accounts.oracle_feed,
        &price_feed_program,
        oracle_scale,
        accounts.clock.slot.get(),
        max_confidence_bps,
    )?;
    let unix_timestamp = accounts.clock.unix_timestamp.get();
    accounts.pool.set_inner(PoolInner {
        authority: *accounts.authority.address(),
        collateral_mint: *accounts.collateral_mint.address(),
        oracle_feed: *accounts.oracle_feed.address(),
        price_feed_program,
        custody_vault: *accounts.custody_vault.address(),
        lp_mint: *accounts.lp_mint.address(),
        oracle_scale,
        liquidity: 0,
        total_collateral: 0,
        program_fees: 0,
        insurance_fund: 0,
        long_size: 0,
        short_size: 0,
        long_size_scaled: 0,
        short_size_scaled: 0,
        net_entry_funding: 0,
        cumulative_funding: 0,
        last_funding_timestamp: unix_timestamp,
        average_price: initial_price,
        last_oracle_price: initial_price,
        average_price_timestamp: unix_timestamp,
        funding_rate_per_second,
        open_fee_bps,
        close_fee_bps,
        initial_margin_bps,
        maintenance_margin_bps,
        liquidation_fee_bps,
        max_confidence_bps,
        max_price_deviation_bps,
        insurance_fee_bps,
        profit_warmup_slots,
        bump: bumps.pool,
    });
    Ok(())
}
