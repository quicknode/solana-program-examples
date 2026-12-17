use {
    crate::{error::TransferError, state::TransferSwitch},
    anchor_lang::prelude::*,
    anchor_spl::{
        token_2022::spl_token_2022::{
            extension::{
                transfer_hook::TransferHookAccount, BaseStateWithExtensionsMut,
                PodStateWithExtensions, PodStateWithExtensionsMut,
            },
            pod::PodAccount,
        },
        token_interface::Mint,
    },
};

#[derive(Accounts)]
pub struct TransferHookAccountConstraints<'info> {
    /// CHECK: Sender token account
    #[account()]
    pub source_token_account: UncheckedAccount<'info>,

    /// The mint of the token transferring
    #[account()]
    pub token_mint: InterfaceAccount<'info, Mint>,

    /// CHECK: Recipient token account
    #[account()]
    pub receiver_token_account: UncheckedAccount<'info>,

    /// CHECK: the transfer authority: the owner of the source token account,
    /// or a delegate the owner approved. Not used to pick the switch.
    #[account()]
    pub wallet: UncheckedAccount<'info>,

    /// CHECK: extra account metas
    #[account(
        seeds = [b"extra-account-metas", token_mint.key().as_ref()],
        bump,
    )]
    pub extra_account_metas_list: UncheckedAccount<'info>,

    /// The switch of the wallet that owns the source token account.
    /// `handle_assert_switch_is_for_token_owner` checks the wallet.
    #[account(
        seeds=[wallet_switch.wallet.as_ref()],
        bump = wallet_switch.bump,
    )]
    pub wallet_switch: Account<'info, TransferSwitch>,
}

pub fn handle_assert_switch_is_on(accounts: &mut TransferHookAccountConstraints) -> Result<()> {
    if !accounts.wallet_switch.on {
        return err!(TransferError::SwitchNotOn);
    }
    Ok(())
}

/// The switch must belong to the wallet that owns the tokens being moved.
/// A delegate can sign a transfer, so the transfer authority (`wallet`) is not
/// always the owner. If the hook used the authority's switch, a wallet whose
/// switch is off could approve a delegate whose switch is on and move its
/// tokens anyway.
pub fn handle_assert_switch_is_for_token_owner(
    accounts: &mut TransferHookAccountConstraints,
) -> Result<()> {
    let source_token_info = accounts.source_token_account.to_account_info();
    let account_data_ref = source_token_info.try_borrow_data()?;
    let account = PodStateWithExtensions::<PodAccount>::unpack(&account_data_ref)
        .map_err(|_| ProgramError::InvalidAccountData)?;
    // Compared as bytes because spl-token-2022 and anchor-lang use different
    // versions of the address type.
    if account.base.owner.to_bytes() != accounts.wallet_switch.wallet.to_bytes() {
        return err!(TransferError::SwitchNotForTokenOwner);
    }
    Ok(())
}

pub fn handle_assert_is_transferring(accounts: &mut TransferHookAccountConstraints) -> Result<()> {
    let source_token_info = accounts.source_token_account.to_account_info();
    let mut account_data_ref = source_token_info.try_borrow_mut_data()?;
    // .map_err() needed because spl-token-2022 uses solana-program-error 2.x
    // while anchor-lang 1.0 uses 3.x - structurally identical but different semver types
    let mut account = PodStateWithExtensionsMut::<PodAccount>::unpack(*account_data_ref)
        .map_err(|_| ProgramError::InvalidAccountData)?;
    let account_extension = account
        .get_extension_mut::<TransferHookAccount>()
        .map_err(|_| ProgramError::InvalidAccountData)?;

    if !bool::from(account_extension.transferring) {
        return err!(TransferError::IsNotCurrentlyTransferring);
    }

    Ok(())
}
