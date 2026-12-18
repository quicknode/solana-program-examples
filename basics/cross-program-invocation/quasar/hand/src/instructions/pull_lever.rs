use {
    quasar_lang::{
        cpi::{Cpi, CpiAccount},
        prelude::*,
    },
    solana_msg::sol_log,
};

/// The lever's `switch_power` discriminator.
const SWITCH_POWER: u8 = 1;
/// The room the lever's `SwitchPowerArgs` gives the name.
const NAME_ROOM: usize = 50;
/// The lever's `switch_power` instruction data: the discriminator, then the
/// name as an `ArrayString<50>`, a `u32` length and all 50 bytes of room.
const SWITCH_POWER_DATA_LEN: usize = 1 + 4 + NAME_ROOM;

/// Accounts for the hand program's pull_lever instruction.
/// The lever_program uses `Program<LeverProgram>` with a custom marker type
/// that implements `ProgramId`. Quasar checks that the account is
/// executable, and the CPI below always goes to `LeverProgram::ID`: the
/// runtime fails the call unless that program is among the instruction's
/// accounts.
#[derive(Accounts)]
pub struct PullLeverAccountConstraints {
    #[account(mut)]
    pub power: UncheckedAccount,
    pub lever_program: Program<crate::LeverProgram>,
}

#[inline(always)]
pub fn handle_pull_lever(accounts: &mut PullLeverAccountConstraints, name: &str) -> Result<()> {
    sol_log("Hand is pulling the lever!");

    // Build the switch_power instruction data for the lever program.
    //
    // Wire format: [discriminator = 1] [name length: u32 LE] [50 bytes of
    // room, the name first]. Quasar 0.2 instruction data has one size, so
    // the lever only accepts exactly these 55 bytes. `name` came from this
    // program's own `ArrayString<50>`, so it fits the room.
    let name_bytes = name.as_bytes();
    let mut data = [0u8; SWITCH_POWER_DATA_LEN];
    data[0] = SWITCH_POWER;
    data[1..5].copy_from_slice(&(name_bytes.len() as u32).to_le_bytes());
    data[5..5 + name_bytes.len()].copy_from_slice(name_bytes);

    Cpi::new(
        &accounts.lever_program,
        [CpiAccount::writable(&mut accounts.power)],
        data,
    )
    .invoke()
}
