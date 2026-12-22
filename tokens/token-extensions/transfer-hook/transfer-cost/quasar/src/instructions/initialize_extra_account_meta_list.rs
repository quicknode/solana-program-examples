use {
    crate::{
        extra_account_metas::{EXTRA_ACCOUNT_META_LIST_SIZE, write_extra_account_metas},
        state::{Counter, ExtraAccountMetaListPda},
    },
    quasar_lang::{prelude::*, sysvar::RentSource},
    quasar_spl::prelude::*,
};

#[derive(Accounts)]
pub struct InitializeExtraAccountMetaListAccountConstraints {
    #[account(mut)]
    pub payer: Signer,

    // Unchecked: the account does not exist yet, and its data is the list in
    // the format of `spl-tlv-account-resolution`, which has no Quasar type.
    #[account(mut, seeds(mint))]
    pub extra_account_meta_list: Pda<UncheckedAccount, ExtraAccountMetaListPda>,

    pub mint: InterfaceAccount<Mint>,

    #[account(init(payer = payer), seeds(mint))]
    pub counter_account: Pda<Account<Counter>>,

    pub system_program: Program<SystemProgram>,
}

/// Create the mint's ExtraAccountMetaList and counter accounts. Anyone may
/// do this for any mint, once.
#[inline(always)]
pub fn handle_initialize_extra_account_meta_list(
    accounts: &mut InitializeExtraAccountMetaListAccountConstraints,
) -> Result<()> {
    // The list's PDA signs for its own creation.
    let signer = ExtraAccountMetaListPda::seeds(&accounts.mint)
        .with_bump(accounts.extra_account_meta_list.bump());
    quasar_lang::system::create(
        &accounts.system_program,
        &accounts.payer,
        &mut accounts.extra_account_meta_list,
        EXTRA_ACCOUNT_META_LIST_SIZE,
        &crate::ID,
        Some(&signer),
        &RentSource::new(None),
    )?;
    write_extra_account_metas(accounts.extra_account_meta_list.data_mut());

    let bump = accounts.counter_account.bump();
    accounts
        .counter_account
        .set_inner(&Counter { count: 0, bump })
}
