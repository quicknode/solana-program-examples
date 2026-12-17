use {
    anchor_lang::{
        prelude::*,
        system_program::{create_account, CreateAccount},
    },
    anchor_spl::token_interface::Mint,
    spl_tlv_account_resolution::{
        account::ExtraAccountMeta, seeds::Seed, state::ExtraAccountMetaList,
    },
    spl_transfer_hook_interface::instruction::ExecuteInstruction,
};

#[derive(Accounts)]
pub struct InitializeExtraAccountMetasAccountConstraints {
    #[account(mut)]
    pub payer: Signer,

    #[account()]
    pub token_mint: InterfaceAccount<Mint>,

    /// CHECK: extra accoumt metas list
    #[account(
        mut,
        seeds = [b"extra-account-metas", token_mint.address().as_ref()],
        bump,
    )]
    pub extra_account_metas_list: UncheckedAccount,

    pub system_program: Program<System>,
}

pub fn handle_initialize_extra_account_metas_list(
    accounts: &mut InitializeExtraAccountMetasAccountConstraints,
    bumps: &InitializeExtraAccountMetasAccountConstraintsBumps,
) -> Result<()> {
    // .map_err() needed because spl-tlv-account-resolution uses solana-program-error 2.x
    // while anchor-lang v2 uses 3.x - structurally identical but different semver types
    let account_metas = vec![
        // 5 - the switch of the wallet that owns the source token account.
        // The owner is read from the token account's data (bytes 32..64), not
        // taken from the transfer authority at index 3: the authority can be
        // a delegate, and a delegate's switch says nothing about the owner.
        ExtraAccountMeta::new_with_seeds(
            &[Seed::AccountData {
                account_index: 0, // source token account
                data_index: 32,   // offset of the `owner` field
                length: 32,
            }],
            false, // is_signer
            false, // is_writable
        )
        .map_err(|_| ProgramError::InvalidArgument)?,
    ];

    // calculate account size
    // unwrap is safe for known-good input (count of metas we just created)
    let account_size = ExtraAccountMetaList::size_of(account_metas.len()).unwrap() as u64;

    // calculate minimum required lamports
    let lamports = Rent::get()?.try_minimum_balance(account_size as usize)?;

    let mint = accounts.token_mint.address();
    let signer_seeds: &[&[&[u8]]] = &[&[
        b"extra-account-metas",
        mint.as_ref(),
        &[bumps.extra_account_metas_list],
    ]];

    create_account(
        CpiContext::<_, 2>::new(
            accounts.system_program.address(),
            CreateAccount {
                from: accounts.payer.cpi_handle_mut(),
                to: accounts.extra_account_metas_list.cpi_handle_mut(),
            },
        )
        .with_signer(signer_seeds),
        lamports,
        account_size,
        &crate::ID,
    )?;

    // Initialize the account data to store the list of ExtraAccountMetas
    let mut list_view = *accounts.extra_account_metas_list.account();
    ExtraAccountMetaList::init::<ExecuteInstruction>(
        &mut list_view.try_borrow_mut()?,
        &account_metas,
    )
    .map_err(|_| ProgramError::InvalidAccountData)?;

    Ok(())
}
