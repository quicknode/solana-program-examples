use {crate::state::PowerStatus, quasar_lang::prelude::*, solana_msg::sol_log};

/// Accounts for toggling the power switch.
#[derive(Accounts)]
pub struct SwitchPowerAccountConstraints {
    #[account(mut)]
    pub power: Account<PowerStatus>,
}

#[inline(always)]
pub fn handle_switch_power(accounts: &mut SwitchPowerAccountConstraints, name: &str) -> Result<()> {
    let new_state = !accounts.power.is_on();
    accounts.power.set_is_on(new_state)?;

    // `sol_log` takes a `&str`, so the name is logged on its own line.
    // Logging it verifies the wire format end-to-end: a caller that encodes
    // the name wrongly would surface here as a corrupted or rejected name.
    sol_log("Someone is pulling the power switch!");
    sol_log(name);

    if new_state {
        sol_log("The power is now on.");
    } else {
        sol_log("The power is now off!");
    }

    Ok(())
}
