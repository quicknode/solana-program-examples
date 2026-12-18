use {
    quasar_lang::{
        cpi::{Cpi, CpiAccount},
        prelude::*,
    },
    quasar_spl::prelude::*,
};

/// SPL Token's `TransferChecked` instruction index.
const TRANSFER_CHECKED: u8 = 12;

/// Moves `amount` tokens of `mint` from `from` to `to`, with `authority`
/// signing. The Token program refuses the transfer unless `mint` is both
/// accounts' mint and `decimals` its decimals.
///
/// Quasar 0.2.0's `quasar_spl::token` has no `transfer_checked`, so the call
/// is built by hand: the tag, the amount (little-endian `u64`), then the
/// decimals, as `spl_token::instruction::TransferChecked` lays it out. A
/// hand-built call does not tell Quasar that it keeps both token accounts
/// token accounts, so call `reload()` on `from` or `to` before reading or
/// passing either again.
pub fn transfer_checked<'a, A: Wrapper>(
    token_program: &'a Program<Token>,
    from: &'a mut InterfaceAccount<TokenAccount>,
    mint: &'a InterfaceAccount<Mint>,
    to: &'a mut InterfaceAccount<TokenAccount>,
    authority: &'a A,
    amount: u64,
    decimals: u8,
) -> Cpi<'a, Token, 4, 10> {
    let mut data = [0u8; 10];
    data[0] = TRANSFER_CHECKED;
    data[1..9].copy_from_slice(&amount.to_le_bytes());
    data[9] = decimals;
    Cpi::new(
        token_program,
        [
            CpiAccount::writable(from),
            CpiAccount::readonly(mint),
            CpiAccount::writable(to),
            CpiAccount::readonly(authority).signer(),
        ],
        data,
    )
}
