mod error;
mod instructions;
mod state;

use anchor_lang::prelude::*;
use instructions::*;
use spl_discriminator::SplDiscriminate;
use spl_transfer_hook_interface::instruction::{
    ExecuteInstruction, InitializeExtraAccountMetaListInstruction,
};

declare_id!("FjcHckEgXcBhFmSGai3FRpDLiT6hbpV893n8iTxVd81g");

#[program]
pub mod transfer_switch {
    use super::*;

    pub fn configure_admin(context: Context<ConfigureAdminAccountConstraints>) -> Result<()> {
        let bump = context.bumps.admin_config;
        handle_is_admin(context.accounts)?;
        handle_configure_admin(context.accounts, bump)
    }

    #[instruction(discriminator = InitializeExtraAccountMetaListInstruction::SPL_DISCRIMINATOR_SLICE)]
    pub fn initialize_extra_account_metas_list(
        context: Context<InitializeExtraAccountMetasAccountConstraints>,
    ) -> Result<()> {
        handle_initialize_extra_account_metas_list(context.accounts, context.bumps)
    }

    pub fn switch(context: Context<SwitchAccountConstraints>, on: bool) -> Result<()> {
        let bump = context.bumps.wallet_switch;
        handle_switch(context.accounts, on, bump)
    }

    #[instruction(discriminator = ExecuteInstruction::SPL_DISCRIMINATOR_SLICE)]
    pub fn transfer_hook(
        context: Context<TransferHookAccountConstraints>,
        _amount: u64,
    ) -> Result<()> {
        handle_assert_is_transferring(context.accounts)?;
        handle_assert_switch_is_for_token_owner(context.accounts)?;
        handle_assert_switch_is_on(context.accounts)
    }
}
