#![no_std]

use quasar_lang::prelude::*;

pub mod instructions;
pub use instructions::{
    MAXIMUM_PRICE_AGE_SECONDS, PYTH_RECEIVER_PROGRAM_ID, PythExampleError,
    ReadPriceAccountConstraints,
};

declare_id!("GUkjQmrLPFXXNK1bFLKt8XQi6g3TjxcHVspbjDoHvMG2");

#[program]
mod quasar_pyth_example {
    use super::*;

    /// Read and log Pyth price feed data from a PriceUpdateV2 account.
    #[instruction(0)]
    pub fn read_price(mut ctx: Ctx<ReadPriceAccountConstraints>) -> Result<()> {
        instructions::handle_read_price(&mut ctx.accounts)
    }
}
