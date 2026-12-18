#![no_std]

use quasar_lang::{prelude::*, zeropod::ArrayString};

pub mod instructions;
pub use instructions::{CreateTokenAccountConstraints, MintTokenAccountConstraints};

declare_id!("3of89Z9jwek9zrFgpCWc9jZvQvitpVMxpZNsrAD2vQUD");

/// The token's Metaplex metadata. Capacities follow the Metaplex Token
/// Metadata limits: name <= 32, symbol <= 10, uri <= 200 bytes. Instruction
/// data has one size in Quasar 0.2, so each string is a `u32` length followed
/// by all of its room.
#[derive(InstructionData)]
pub struct TokenMetadataArgs {
    pub token_name: ArrayString<32>,
    pub token_symbol: ArrayString<10>,
    pub token_uri: ArrayString<200>,
}

/// How many minor units (the raw integer the token program operates on) to
/// mint. No scaling happens onchain.
#[derive(InstructionData)]
pub struct Amount {
    pub amount: u64,
}

/// Token minter with Metaplex metadata.
///
/// Two instructions:
/// - `create_token` - creates a mint and associated Metaplex metadata account
/// - `mint_token` - mints tokens to a recipient's token account
#[program]
mod quasar_token_minter {
    use super::*;

    #[instruction(0)]
    pub fn create_token(ctx: Ctx<CreateTokenAccountConstraints, TokenMetadataArgs>) -> Result<()> {
        let TokenMetadataArgs {
            token_name,
            token_symbol,
            token_uri,
        } = ctx.data;
        instructions::handle_create_token(ctx.accounts, &token_name, &token_symbol, &token_uri)
    }

    /// Mint `amount` minor units of the token to the recipient.
    #[instruction(1)]
    pub fn mint_token(mut ctx: Ctx<MintTokenAccountConstraints, Amount>) -> Result<()> {
        let amount = ctx.data.amount;
        instructions::handle_mint_token(&mut ctx.accounts, amount)
    }
}
