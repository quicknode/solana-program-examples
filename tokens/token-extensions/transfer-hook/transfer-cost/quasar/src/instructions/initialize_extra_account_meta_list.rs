use {
    crate::{
        extra_account_metas::{write_extra_account_metas, EXTRA_ACCOUNT_META_LIST_SIZE},
        state::{Counter, CounterInner, ExtraAccountMetaListPda},
    },
    quasar_lang::{cpi::Seed, prelude::*, sysvars::Sysvar as _},
    quasar_spl::prelude::*,
};

#[derive(Accounts)]
pub struct InitializeExtraAccountMetaListAccountConstraints {
    #[account(mut)]
    pub payer: Signer,

    // Unchecked: the account does not exist yet, and its data is the list in
    // the format of `spl-tlv-account-resolution`, which has no Quasar type.
    #[account(mut, address = ExtraAccountMetaListPda::seeds(mint.address()))]
    pub extra_account_meta_list: UncheckedAccount,

    pub mint: InterfaceAccount<Mint>,

    #[account(mut, init, payer = payer, address = Counter::seeds(mint.address()))]
    pub counter_account: Account<Counter>,

    pub system_program: Program<SystemProgram>,
}

/// Create the mint's ExtraAccountMetaList and counter accounts. Anyone may
/// do this for any mint, once.
#[inline(always)]
pub fn handle_initialize_extra_account_meta_list(
    accounts: &mut InitializeExtraAccountMetaListAccountConstraints,
    bumps: &InitializeExtraAccountMetaListAccountConstraintsBumps,
) -> Result<(), ProgramError> {
    let bump = [bumps.extra_account_meta_list];
    let seeds = [
        Seed::from(b"extra-account-metas" as &[u8]),
        Seed::from(accounts.mint.address().as_ref()),
        Seed::from(&bump as &[u8]),
    ];
    accounts
        .system_program
        .create_account(
            &accounts.payer,
            &accounts.extra_account_meta_list,
            Rent::get()?.try_minimum_balance(EXTRA_ACCOUNT_META_LIST_SIZE)?,
            EXTRA_ACCOUNT_META_LIST_SIZE as u64,
            &crate::ID,
        )
        .invoke_signed(&seeds)?;

    // SAFETY: `UncheckedAccount` is `#[repr(transparent)]` over
    // `AccountView`, so the cast is sound.
    let extra_account_meta_list = unsafe {
        &mut *(&mut accounts.extra_account_meta_list as *mut UncheckedAccount as *mut AccountView)
    };
    write_extra_account_metas(&mut extra_account_meta_list.try_borrow_mut()?);

    accounts.counter_account.set_inner(CounterInner {
        count: 0,
        bump: bumps.counter_account,
    });

    Ok(())
}
