#![no_std]

use quasar_lang::{
    cpi::{Cpi, CpiAccount},
    pda::SignerSeeds,
    prelude::*,
    sysvar::RentSource,
    wrapper::ProgramId,
};
use quasar_spl::prelude::Token2022;

declare_id!("5LdYbHiUsFxVG8bfqoeBkhBYMRmWZb3BoLuABgYW7coB");

/// The new default state for token accounts of the mint.
/// 0 = Uninitialized, 1 = Initialized, 2 = Frozen
#[derive(InstructionData)]
pub struct UpdateDefaultStateArgs {
    pub account_state: u8,
}

/// Creates a mint with the DefaultAccountState extension (frozen by default),
/// and allows updating the default state.
#[program]
mod quasar_default_account_state {
    use super::*;

    /// Create a new mint with DefaultAccountState extension set to frozen.
    /// The mint account must be a signer (keypair created client-side).
    #[instruction(0)]
    pub fn initialize(mut ctx: Ctx<InitializeAccountConstraints>) -> Result<()> {
        handle_initialize(&mut ctx.accounts)
    }

    /// Update the default account state on an existing mint.
    /// 0 = Uninitialized, 1 = Initialized, 2 = Frozen
    #[instruction(1)]
    pub fn update_default_state(
        mut ctx: Ctx<UpdateDefaultStateAccountConstraints, UpdateDefaultStateArgs>,
    ) -> Result<()> {
        let account_state = ctx.data.account_state;
        handle_update_default_state(&mut ctx.accounts, account_state)
    }
}

#[derive(Accounts)]
pub struct InitializeAccountConstraints {
    #[account(mut)]
    pub payer: Signer,
    #[account(mut)]
    pub mint_account: Signer,
    pub token_program: Program<Token2022>,
    pub system_program: Program<SystemProgram>,
}

#[inline(always)]
fn handle_initialize(accounts: &mut InitializeAccountConstraints) -> Result<()> {
    // 165 (base account) + 1 (account type) + 4 (TLV header) + 1 (DefaultAccountState data) = 171 bytes
    let mint_size = 171;

    // 1. Create account owned by Token Extensions
    quasar_lang::system::create(
        &accounts.system_program,
        &accounts.payer,
        &mut accounts.mint_account,
        mint_size,
        &Token2022::ID,
        None::<&SignerSeeds<'_, 0>>,
        &RentSource::new(None),
    )?;

    // 2. Initialize DefaultAccountState extension (frozen = 2)
    // Instruction: ExtensionInstruction(DefaultAccountStateInitialize) = [28, 0, 2]
    let ext_data: [u8; 3] = [28, 0, 2]; // opcode 28, sub-opcode 0, state = Frozen
    Cpi::new(
        &accounts.token_program,
        [CpiAccount::writable(&mut accounts.mint_account)],
        ext_data,
    )
    .invoke()?;

    // 3. InitializeMint2: opcode 20, decimals, mint_authority, freeze_authority_option, freeze_authority
    // COption<Pubkey> is encoded as 1-byte flag (1 = Some, 0 = None) + 32-byte pubkey
    // Total: 1 (opcode) + 1 (decimals) + 32 (mint_authority) + 1 (COption flag) + 32 (freeze_authority) = 67 bytes
    let mut mint_data = [0u8; 67];
    mint_data[0] = 20; // InitializeMint2
    mint_data[1] = 2; // decimals
    mint_data[2..34].copy_from_slice(accounts.payer.address().as_ref());
    mint_data[34] = 1; // COption::Some flag
    mint_data[35..67].copy_from_slice(accounts.payer.address().as_ref());

    Cpi::new(
        &accounts.token_program,
        [CpiAccount::writable(&mut accounts.mint_account)],
        mint_data,
    )
    .invoke()
}

#[derive(Accounts)]
pub struct UpdateDefaultStateAccountConstraints {
    #[account(mut)]
    pub freeze_authority: Signer,
    #[account(mut)]
    pub mint_account: UncheckedAccount,
    pub token_program: Program<Token2022>,
}

#[inline(always)]
fn handle_update_default_state(
    accounts: &mut UpdateDefaultStateAccountConstraints,
    account_state: u8,
) -> Result<()> {
    // DefaultAccountState Update: opcode 28, sub-opcode 1, new state
    let data: [u8; 3] = [28, 1, account_state];
    Cpi::new(
        &accounts.token_program,
        [
            CpiAccount::writable(&mut accounts.mint_account),
            CpiAccount::readonly(&accounts.freeze_authority).signer(),
        ],
        data,
    )
    .invoke()
}
