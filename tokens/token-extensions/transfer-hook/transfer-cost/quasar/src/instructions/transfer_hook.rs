use {
    crate::{
        errors::TransferError,
        extra_account_metas::{AssociatedTokenProgram, WSOL_MINT},
        state::{Counter, DelegatePda, ExtraAccountMetaListPda},
        token_extensions::{check_is_transferring, check_mint_uses_this_hook},
    },
    quasar_lang::{
        cpi::{Cpi, CpiAccount},
        prelude::*,
    },
    quasar_spl::prelude::*,
};

/// The data of the transfer hook interface's Execute instruction: the amount
/// being transferred.
#[derive(InstructionData)]
pub struct ExecuteArgs {
    pub amount: u64,
}

/// The Classic Token Program's `TransferChecked` instruction. Quasar 0.2.0
/// has no helper for it, so the hook builds the call itself: the tag, the
/// amount and the decimals.
const TRANSFER_CHECKED: u8 = 12;

// The order of these accounts is fixed. The first four are the accounts of
// the transfer, the fifth is the mint's ExtraAccountMetaList, and the rest
// are the accounts that list names, in its order. The Token Extensions
// Program passes them all when it calls the hook.
//
// The token accounts and mints load as `InterfaceAccount`, which accepts
// either token program. The handler's checks on the mint's and the source's
// extensions hold only for Token Extensions Program accounts, and the
// Classic Token Program, which moves the fee, refuses wrapped SOL accounts
// of any other program.
#[derive(Accounts)]
pub struct TransferHookAccountConstraints {
    #[account(token(mint = mint, authority = owner))]
    pub source_token: InterfaceAccount<TokenAccount>,

    pub mint: InterfaceAccount<Mint>,

    // Checked in the handler to be a token account of `mint`, after the
    // checks that the call is part of a transfer of this hook's token.
    pub destination_token: InterfaceAccount<TokenAccount>,

    // Unchecked: a wallet or a PDA of any program can own a token account.
    // It pays the fee, and `source_token` and `sender_wsol_token_account`
    // are both checked to be its accounts.
    pub owner: UncheckedAccount,

    #[account(seeds(mint))]
    pub extra_account_meta_list: Pda<UncheckedAccount, ExtraAccountMetaListPda>,

    // Checked in the handler to be the wrapped SOL mint.
    pub wsol_mint: InterfaceAccount<Mint>,

    pub token_program: Program<Token>,

    pub associated_token_program: Program<AssociatedTokenProgram>,

    // Unchecked: the delegate holds no data. It exists to sign.
    #[account(mut, seeds())]
    pub delegate: Pda<UncheckedAccount, DelegatePda>,

    #[account(mut, token(mint = wsol_mint, authority = delegate))]
    pub delegate_wsol_token_account: InterfaceAccount<TokenAccount>,

    #[account(mut, token(mint = wsol_mint, authority = owner))]
    pub sender_wsol_token_account: InterfaceAccount<TokenAccount>,

    #[account(mut, seeds(mint))]
    pub counter_account: Pda<Account<Counter>>,
}

/// Count the transfer and charge the sender `amount` lamports of wrapped SOL.
#[inline(always)]
pub fn handle_transfer_hook(
    accounts: &mut TransferHookAccountConstraints,
    amount: u64,
) -> Result<()> {
    check_is_transferring(accounts.source_token.data())?;
    check_mint_uses_this_hook(accounts.mint.data())?;
    require!(
        *accounts.wsol_mint.address() == WSOL_MINT,
        TransferError::FeeTokenIsNotWrappedSol
    );
    require!(
        accounts.destination_token.mint() == accounts.mint.address(),
        ProgramError::InvalidAccountData
    );

    let new_count = accounts
        .counter_account
        .count()
        .checked_add(1)
        .ok_or(TransferError::CounterOverflow)?;
    accounts.counter_account.set_count(new_count)?;

    let mut data = [0u8; 10];
    data[0] = TRANSFER_CHECKED;
    data[1..9].copy_from_slice(&amount.to_le_bytes());
    data[9] = accounts.wsol_mint.decimals();
    let signer = DelegatePda::seeds().with_bump(accounts.delegate.bump());
    Cpi::new(
        &accounts.token_program,
        [
            CpiAccount::writable(&mut accounts.sender_wsol_token_account),
            CpiAccount::readonly(&accounts.wsol_mint),
            CpiAccount::writable(&mut accounts.delegate_wsol_token_account),
            CpiAccount::readonly(&accounts.delegate).signer(),
        ],
        data,
    )
    .invoke_signed(&signer)
}
