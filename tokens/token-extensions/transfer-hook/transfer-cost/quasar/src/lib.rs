#![no_std]

use quasar_lang::prelude::*;

pub mod errors;
pub mod extra_account_metas;
pub mod instructions;
pub mod state;
pub mod token_extensions;

pub use errors::TransferError;
pub use instructions::ExecuteArgs;
use instructions::{
    InitializeExtraAccountMetaListAccountConstraints, TransferHookAccountConstraints,
    handle_initialize_extra_account_meta_list, handle_transfer_hook,
};

declare_id!("FjcHckEgXcBhFmSGai3FRpDLiT6hbpV893n8iTxVd81g");

/// Transfer hook that charges a fee in wrapped SOL on every transfer: one
/// lamport of wrapped SOL for each minor unit of the token transferred.
///
/// The sender's signature does not reach a transfer hook, so the hook cannot
/// take SOL from the sender's wallet. Every holder approves the delegate PDA
/// to spend their wrapped SOL, and the hook signs as that PDA to move the fee
/// from the sender's wrapped SOL token account to the delegate's.
///
/// Every discriminator is 8 bytes wide, as the transfer hook interface's are.
#[program]
mod quasar_transfer_hook_cost {
    use super::*;

    /// Discriminator = sha256("spl-transfer-hook-interface:initialize-extra-account-metas")[:8]
    #[instruction([43, 34, 13, 49, 167, 88, 235, 235])]
    pub fn initialize_extra_account_meta_list(
        mut ctx: Ctx<InitializeExtraAccountMetaListAccountConstraints>,
    ) -> Result<()> {
        handle_initialize_extra_account_meta_list(&mut ctx.accounts)
    }

    /// Discriminator = sha256("spl-transfer-hook-interface:execute")[:8]
    #[instruction([105, 37, 101, 197, 75, 251, 102, 26])]
    pub fn transfer_hook(mut ctx: Ctx<TransferHookAccountConstraints, ExecuteArgs>) -> Result<()> {
        let amount = ctx.data.amount;
        handle_transfer_hook(&mut ctx.accounts, amount)
    }
}
