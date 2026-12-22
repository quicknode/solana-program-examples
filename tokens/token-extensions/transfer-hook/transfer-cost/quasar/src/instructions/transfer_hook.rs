use {
    crate::{
        errors::TransferError,
        extra_account_metas::WSOL_MINT,
        state::{Counter, DelegatePda, ExtraAccountMetaListPda},
        token_extensions::{check_is_transferring, check_mint_uses_this_hook},
    },
    quasar_lang::{cpi::Seed, prelude::*},
    quasar_spl::prelude::*,
};

// The order of these accounts is fixed. The first four are the accounts of
// the transfer, the fifth is the mint's ExtraAccountMetaList, and the rest
// are the accounts that list names, in its order. The Token Extensions
// Program passes them all when it calls the hook.
#[derive(Accounts)]
pub struct TransferHookAccountConstraints {
    #[account(token(mint = mint, authority = owner))]
    pub source_token: Account<Token2022>,

    pub mint: Account<Mint2022>,

    // Checked in the handler to be a token account of `mint`. The `token`
    // constraint also needs the account's owner, which the hook is not given.
    pub destination_token: Account<Token2022>,

    // Unchecked: a wallet or a PDA of any program can own a token account.
    // It pays the fee, and `source_token` and `sender_wsol_token_account`
    // are both checked to be its accounts.
    pub owner: UncheckedAccount,

    #[account(address = ExtraAccountMetaListPda::seeds(mint.address()))]
    pub extra_account_meta_list: UncheckedAccount,

    // Checked in the handler to be the wrapped SOL mint.
    pub wsol_mint: Account<Mint>,

    pub token_program: Program<TokenProgram>,

    pub associated_token_program: Program<AssociatedTokenProgram>,

    // Unchecked: the delegate holds no data. It exists to sign.
    #[account(mut, address = DelegatePda::seeds())]
    pub delegate: UncheckedAccount,

    #[account(
        mut,
        token(mint = wsol_mint, authority = delegate, token_program = token_program),
    )]
    pub delegate_wsol_token_account: Account<Token>,

    #[account(
        mut,
        token(mint = wsol_mint, authority = owner, token_program = token_program),
    )]
    pub sender_wsol_token_account: Account<Token>,

    #[account(mut, address = Counter::seeds(mint.address()))]
    pub counter_account: Account<Counter>,
}

/// Count the transfer and charge the sender `amount` lamports of wrapped SOL.
#[inline(always)]
pub fn handle_transfer_hook(
    accounts: &mut TransferHookAccountConstraints,
    amount: u64,
    bumps: &TransferHookAccountConstraintsBumps,
) -> Result<(), ProgramError> {
    check_is_transferring(accounts.source_token.to_account_view())?;
    check_mint_uses_this_hook(accounts.mint.to_account_view())?;
    require_keys_eq!(
        *accounts.wsol_mint.address(),
        WSOL_MINT,
        TransferError::FeeTokenIsNotWrappedSol
    );
    require_keys_eq!(
        *accounts.destination_token.mint(),
        *accounts.mint.address(),
        ProgramError::InvalidAccountData
    );

    let count: u64 = accounts.counter_account.count.into();
    let new_count = count.checked_add(1).ok_or(TransferError::CounterOverflow)?;
    accounts.counter_account.count = PodU64::from(new_count);

    let delegate_bump = [bumps.delegate];
    let delegate_seeds = [
        Seed::from(b"delegate" as &[u8]),
        Seed::from(&delegate_bump as &[u8]),
    ];
    accounts
        .token_program
        .transfer_checked(
            &accounts.sender_wsol_token_account,
            &accounts.wsol_mint,
            &accounts.delegate_wsol_token_account,
            &accounts.delegate,
            amount,
            accounts.wsol_mint.decimals(),
        )
        .invoke_signed(&delegate_seeds)
}
