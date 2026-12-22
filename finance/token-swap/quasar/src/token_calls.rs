//! SPL Token calls that Quasar 0.2.0's `quasar_spl::token` does not provide,
//! built by hand with the instruction layouts from the SPL Token sources.

use {
    quasar_lang::{
        cpi::{Cpi, CpiAccount},
        prelude::*,
    },
    quasar_spl::prelude::*,
};

/// SPL Token's `TransferChecked` instruction index.
const TRANSFER_CHECKED: u8 = 12;
/// SPL Token's `InitializeAccount3` instruction index.
const INITIALIZE_ACCOUNT_3: u8 = 18;
/// SPL Token's `InitializeMint2` instruction index.
const INITIALIZE_MINT_2: u8 = 20;

/// The length of a classic SPL Token account.
pub const TOKEN_ACCOUNT_LEN: usize = 165;
/// The length of a classic SPL Token mint.
pub const MINT_LEN: usize = 82;

/// Moves `amount` tokens of `mint` from `from` to `to`, with `authority`
/// signing. The Token program refuses the transfer unless `mint` is both
/// accounts' mint and `decimals` its decimals.
///
/// The data is the tag, the amount (little-endian `u64`), then the decimals,
/// as `spl_token::instruction::TransferChecked` lays it out. A hand-built
/// call does not tell Quasar that it keeps both token accounts token
/// accounts, so call `reload()` on `from` or `to` before reading or passing
/// either again.
pub fn transfer_checked<'a, F: Wrapper, M: Wrapper, T: Wrapper, A: Wrapper>(
    token_program: &'a Program<Token>,
    from: &'a mut F,
    mint: &'a M,
    to: &'a mut T,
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

/// Initializes `account`, already created with the token account's length
/// and owned by the Token program, as a token account of `mint` owned by
/// `owner`, with the tag, then the owner, as
/// `spl_token::instruction::InitializeAccount3` lays it out. Quasar 0.2.0's
/// `init(..), token(..)` cannot create a token account at a PDA (it takes no
/// `seeds`), or one whose mint the same instruction creates, so the pool's
/// reserves and the creator's LP token account are created by hand and
/// initialized with this call.
pub fn initialize_account3<'a, W: Wrapper, M: Wrapper>(
    token_program: &'a Program<Token>,
    account: &'a mut W,
    mint: &'a M,
    owner: &Address,
) -> Cpi<'a, Token, 2, 33> {
    let mut data = [0u8; 33];
    data[0] = INITIALIZE_ACCOUNT_3;
    data[1..].copy_from_slice(owner.as_ref());
    Cpi::new(
        token_program,
        [CpiAccount::writable(account), CpiAccount::readonly(mint)],
        data,
    )
}

/// Initializes `mint`, already created with the mint's length and owned by
/// the Token program, with `decimals` and `authority` as its mint authority
/// and no freeze authority: the tag, the decimals, the authority, then a
/// `0` tag for the absent freeze authority, as
/// `spl_token::instruction::InitializeMint2` lays it out. Quasar 0.2.0's
/// `init(..), mint(..)` takes no `seeds`, so the LP mint is created at its
/// PDA by hand and initialized with this call.
pub fn initialize_mint2<'a, W: Wrapper>(
    token_program: &'a Program<Token>,
    mint: &'a mut W,
    decimals: u8,
    authority: &Address,
) -> Cpi<'a, Token, 1, 35> {
    let mut data = [0u8; 35];
    data[0] = INITIALIZE_MINT_2;
    data[1] = decimals;
    data[2..34].copy_from_slice(authority.as_ref());
    Cpi::new(token_program, [CpiAccount::writable(mint)], data)
}
