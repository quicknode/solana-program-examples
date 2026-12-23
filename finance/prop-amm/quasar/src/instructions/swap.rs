use {
    crate::{
        constants::{DIRECTION_BUY_BASE, DIRECTION_SELL_BASE},
        instructions::shared::{self, err, error, market_signer},
        state::Market,
        token_calls::transfer_checked,
    },
    quasar_lang::prelude::*,
    quasar_spl::prelude::*,
};

#[derive(Accounts)]
pub struct Swap {
    #[account(mut)]
    pub trader: Signer,
    #[account(
        seeds(
            base_mint,
            quote_mint,
            market.operator(),
            market.market_id(),
            bump = market.bump()
        ),
        has_one(oracle_feed),
        has_one(base_vault),
        has_one(quote_vault),
    )]
    pub market: Pda<Account<Market>>,
    /// CHECK: bound to the market via `has_one(oracle_feed)`.
    pub oracle_feed: UncheckedAccount,
    pub base_mint: InterfaceAccount<Mint>,
    pub quote_mint: InterfaceAccount<Mint>,
    #[account(mut)]
    pub base_vault: InterfaceAccount<TokenAccount>,
    #[account(mut)]
    pub quote_vault: InterfaceAccount<TokenAccount>,
    /// The trader's base-token account. Unlike the Anchor sibling (which uses
    /// `init_if_needed`), it must already exist.
    #[account(mut)]
    pub trader_base: InterfaceAccount<TokenAccount>,
    #[account(mut)]
    pub trader_quote: InterfaceAccount<TokenAccount>,
    pub token_program: Program<Token>,
    pub clock: Sysvar<Clock>,
}

/// Fill a swap against the operator's quote. The price does not depend on the
/// vault balances, the size of the trade, or who traded before you: it is the
/// oracle price plus or minus the spread, full stop. The balances only decide
/// whether the market *can* fill you.
#[inline(always)]
pub fn handle_swap(
    accounts: &mut Swap,
    direction: u8,
    amount_in: u64,
    minimum_amount_out: u64,
) -> Result<()> {
    let market = &accounts.market;
    if market.paused() != 0 {
        return Err(err(error::MARKET_PAUSED));
    }
    if amount_in == 0 {
        return Err(err(error::ZERO_AMOUNT));
    }

    let oracle_scale = market.oracle_scale();
    let base_decimals = market.base_decimals();
    let quote_decimals = market.quote_decimals();
    let spread_bps = market.spread_bps();

    // The feed's owning program, freshness, scale, and confidence are all
    // enforced inside the read.
    let slot = accounts.clock.slot();
    let oracle_price = shared::read_oracle_price(
        &accounts.oracle_feed,
        market.price_feed_program(),
        oracle_scale,
        slot,
        market.max_confidence_bps(),
    )?;

    let (amount_out, respects_oracle_value) = match direction {
        DIRECTION_BUY_BASE => {
            let ask = shared::ask_price(oracle_price, spread_bps)?;
            let base_out = shared::base_out_for_quote_in(
                amount_in,
                ask,
                oracle_scale,
                base_decimals,
                quote_decimals,
            )?;
            let respects = shared::buy_respects_oracle_value(
                amount_in,
                base_out,
                oracle_price,
                oracle_scale,
                base_decimals,
                quote_decimals,
            )?;
            (base_out, respects)
        }
        DIRECTION_SELL_BASE => {
            let bid = shared::bid_price(oracle_price, spread_bps)?;
            let quote_out = shared::quote_out_for_base_in(
                amount_in,
                bid,
                oracle_scale,
                base_decimals,
                quote_decimals,
            )?;
            let respects = shared::sell_respects_oracle_value(
                amount_in,
                quote_out,
                oracle_price,
                oracle_scale,
                base_decimals,
                quote_decimals,
            )?;
            (quote_out, respects)
        }
        _ => return Err(err(error::INVALID_DIRECTION)),
    };

    if amount_out == 0 {
        return Err(err(error::AMOUNT_ROUNDS_TO_ZERO));
    }
    if amount_out < minimum_amount_out {
        return Err(err(error::SLIPPAGE_EXCEEDED));
    }

    // Assert after the math, not just before: the market must never hand out
    // more value than it took in, measured at the raw oracle price.
    if !respects_oracle_value {
        return Err(err(error::INVARIANT_VIOLATED));
    }

    let vault_out_balance = match direction {
        DIRECTION_BUY_BASE => accounts.base_vault.amount(),
        _ => accounts.quote_vault.amount(),
    };
    if amount_out > vault_out_balance {
        return Err(err(error::INSUFFICIENT_INVENTORY));
    }

    // The market owns both vaults and signs the payout with its own seeds.
    let market_id = accounts.market.market_id();
    let signer = market_signer(
        accounts.market.base_mint(),
        accounts.market.quote_mint(),
        accounts.market.operator(),
        &market_id,
        accounts.market.bump(),
    );

    // The trader pays in, then the vault pays out, atomically or not at all.
    if direction == DIRECTION_BUY_BASE {
        let decimals = accounts.quote_mint.decimals();
        transfer_checked(
            &accounts.token_program,
            &mut accounts.trader_quote,
            &accounts.quote_mint,
            &mut accounts.quote_vault,
            &accounts.trader,
            amount_in,
            decimals,
        )
        .invoke()?;
        let decimals = accounts.base_mint.decimals();
        transfer_checked(
            &accounts.token_program,
            &mut accounts.base_vault,
            &accounts.base_mint,
            &mut accounts.trader_base,
            &accounts.market,
            amount_out,
            decimals,
        )
        .invoke_signed(&signer)?;
    } else {
        let decimals = accounts.base_mint.decimals();
        transfer_checked(
            &accounts.token_program,
            &mut accounts.trader_base,
            &accounts.base_mint,
            &mut accounts.base_vault,
            &accounts.trader,
            amount_in,
            decimals,
        )
        .invoke()?;
        let decimals = accounts.quote_mint.decimals();
        transfer_checked(
            &accounts.token_program,
            &mut accounts.quote_vault,
            &accounts.quote_mint,
            &mut accounts.trader_quote,
            &accounts.market,
            amount_out,
            decimals,
        )
        .invoke_signed(&signer)?;
    }

    Ok(())
}
