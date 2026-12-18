use {quasar_lang::prelude::*, solana_msg::sol_log};

/// Minimal accounts context - a signer is needed to submit the transaction.
/// The instruction just processes instruction data (name + height).
#[derive(Accounts)]
pub struct ParkAccountConstraints {
    #[allow(dead_code)]
    pub signer: Signer,
}

#[inline(always)]
pub fn handle_go_to_park(
    _accounts: &mut ParkAccountConstraints,
    _name: &str,
    height: u32,
) -> Result<()> {
    // `sol_log` takes a `&str`, and formatting the name or height into the
    // message would need a heap-allocated `format!`. The program logs static
    // messages instead: the same logic as the Anchor version, without the
    // formatted output.
    sol_log("Welcome to the park!");
    if height > 5 {
        sol_log("You are tall enough to ride this ride. Congratulations.");
    } else {
        sol_log("You are NOT tall enough to ride this ride. Sorry mate.");
    }
    Ok(())
}
