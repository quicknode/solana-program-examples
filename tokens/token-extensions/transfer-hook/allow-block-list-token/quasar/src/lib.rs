#![no_std]

use quasar_lang::prelude::*;

pub mod constants;
pub mod errors;
pub mod instructions;
pub mod state;

use constants::*;
use instructions::{
    AttachToMintAccountConstraints, ChangeModeAccountConstraints, InitConfigAccountConstraints,
    InitMintAccountConstraints, InitWalletAccountConstraints, RemoveWalletAccountConstraints,
    TxHookAccountConstraints,
};

declare_id!("3ku1ZEGvBEEfhaYsAzBZuecTPEa58ZRhoVqHVGpGxVGi");

/// The arguments of `init_mint`, in this order after the discriminator.
// The array lengths are literals because Quasar 0.2.0's IDL build takes only
// a literal array length; the assertion below keeps them equal to the
// `MAX_*` constants the handler checks against.
#[derive(InstructionData)]
pub struct InitMintArgs {
    pub decimals: u8,
    pub freeze_authority: [u8; 32],
    pub permanent_delegate: [u8; 32],
    pub transfer_hook_authority: [u8; 32],
    /// 0 = Allow, 1 = Block, 2 = Mixed.
    pub mode: u8,
    pub threshold: u64,
    pub name: [u8; 32],
    pub name_len: u8,
    pub symbol: [u8; 10],
    pub symbol_len: u8,
    pub uri: [u8; 128],
    pub uri_len: u8,
}

const _: () = assert!(MAX_NAME == 32 && MAX_SYMBOL == 10 && MAX_URI == 128);

/// The data of the transfer hook interface's Execute instruction: the amount
/// being transferred.
#[derive(InstructionData)]
pub struct ExecuteArgs {
    pub amount: u64,
}

/// Whether a new wallet entry allows (`true`) or blocks the wallet.
#[derive(InstructionData)]
pub struct InitWalletArgs {
    pub allowed: bool,
}

/// The mode `change_mode` sets, and the threshold for the Mixed mode.
#[derive(InstructionData)]
pub struct ChangeModeArgs {
    /// 0 = Allow, 1 = Block, 2 = Mixed.
    pub mode: u8,
    pub threshold: u64,
}

/// Allow/Block List Token - a transfer hook program that enforces allow/block
/// lists on Token Extensions transfers using per-wallet PDA entries and mint
/// metadata to control modes (Allow, Block, Mixed/Threshold).
///
/// Every discriminator is 8 bytes wide, as the transfer hook interface's are.
#[program]
mod quasar_abl_token {
    use super::*;

    /// Create a Token Extensions mint with transfer hook, permanent delegate,
    /// metadata pointer, and embedded metadata (including AB mode).
    /// Also initialises the ExtraAccountMetaList PDA.
    ///
    /// Arguments (after discriminator): `InitMintArgs`.
    #[instruction([1, 0, 0, 0, 0, 0, 0, 0])]
    pub fn init_mint(mut ctx: Ctx<InitMintAccountConstraints, InitMintArgs>) -> Result<()> {
        let args = &ctx.data;
        let nl = args.name_len as usize;
        let sl = args.symbol_len as usize;
        let ul = args.uri_len as usize;
        if nl > MAX_NAME || sl > MAX_SYMBOL || ul > MAX_URI {
            return Err(ProgramError::InvalidInstructionData);
        }
        let freeze_addr = Address::new_from_array(args.freeze_authority);
        let delegate_addr = Address::new_from_array(args.permanent_delegate);
        let hook_auth_addr = Address::new_from_array(args.transfer_hook_authority);
        instructions::handle_init_mint(
            &mut ctx.accounts,
            args.decimals,
            &instructions::MintAuthorities {
                freeze: &freeze_addr,
                permanent_delegate: &delegate_addr,
                transfer_hook: &hook_auth_addr,
            },
            &instructions::MintMetadata {
                name: &args.name[..nl],
                symbol: &args.symbol[..sl],
                uri: &args.uri[..ul],
            },
            args.mode,
            args.threshold,
        )
    }

    /// Create the Config PDA with the payer as authority. The payer must be
    /// the program's upgrade authority.
    #[instruction([0, 0, 0, 0, 0, 0, 0, 1])]
    pub fn init_config(mut ctx: Ctx<InitConfigAccountConstraints>) -> Result<()> {
        instructions::handle_init_config(&mut ctx.accounts)
    }

    /// Attach the transfer hook to an existing mint (sets the hook program_id
    /// and creates the ExtraAccountMetaList PDA).
    #[instruction([0, 0, 0, 0, 0, 0, 0, 2])]
    pub fn attach_to_mint(mut ctx: Ctx<AttachToMintAccountConstraints>) -> Result<()> {
        instructions::handle_attach_to_mint(&mut ctx.accounts)
    }

    /// SPL Transfer Hook execute handler. Called by Token Extensions during
    /// transfers to enforce allow/block/threshold rules.
    /// Discriminator = sha256("spl-transfer-hook-interface:execute")[:8]
    #[instruction([105, 37, 101, 197, 75, 251, 102, 26])]
    pub fn tx_hook(mut ctx: Ctx<TxHookAccountConstraints, ExecuteArgs>) -> Result<()> {
        let amount = ctx.data.amount;
        instructions::handle_tx_hook(&mut ctx.accounts, amount)
    }

    /// Create a per-wallet allow/block entry.
    #[instruction([0, 0, 0, 0, 0, 0, 0, 4])]
    pub fn init_wallet(mut ctx: Ctx<InitWalletAccountConstraints, InitWalletArgs>) -> Result<()> {
        let allowed = ctx.data.allowed;
        instructions::handle_init_wallet(&mut ctx.accounts, allowed)
    }

    /// Remove a wallet entry, closing the PDA account.
    #[instruction([0, 0, 0, 0, 0, 0, 0, 5])]
    pub fn remove_wallet(mut ctx: Ctx<RemoveWalletAccountConstraints>) -> Result<()> {
        instructions::handle_remove_wallet(&mut ctx.accounts)
    }

    /// Change the allow/block mode on the mint's metadata.
    #[instruction([0, 0, 0, 0, 0, 0, 0, 6])]
    pub fn change_mode(mut ctx: Ctx<ChangeModeAccountConstraints, ChangeModeArgs>) -> Result<()> {
        let ChangeModeArgs { mode, threshold } = ctx.data;
        instructions::handle_change_mode(&mut ctx.accounts, mode, threshold)
    }
}
