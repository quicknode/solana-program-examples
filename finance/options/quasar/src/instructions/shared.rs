//! The pure contract math and the custody check, ported from the Anchor
//! sibling (`options::contract_math` and `instructions::shared`). Settlement
//! does no arithmetic at all: the option stores the two amounts that change
//! hands, and the only rounding is in the fee split, where the fee rounds up
//! and the writer takes the remainder.

use {
    crate::{
        constants::{BASIS_POINTS_DENOMINATOR, KIND_CALL, KIND_PUT},
        errors::OptionsError,
        state::Market,
    },
    quasar_lang::{
        cpi::{Cpi, CpiAccount},
        prelude::*,
        wrapper::ProgramId,
    },
    quasar_spl::prelude::*,
};

/// An option's terms, as read from the account or the instruction arguments.
#[derive(Clone, Copy)]
pub struct Terms {
    pub kind: u8,
    pub underlying_amount: u64,
    pub strike_amount: u64,
}

impl Terms {
    pub fn is_call(&self) -> bool {
        self.kind == KIND_CALL
    }

    /// What the writer posts: the underlying for a call, the strike for a put.
    pub fn collateral_amount(&self) -> u64 {
        if self.is_call() {
            self.underlying_amount
        } else {
            self.strike_amount
        }
    }

    /// What the holder pays at exercise and the writer later collects: the
    /// mirror of `collateral_amount`, in the other token.
    pub fn exercise_payment(&self) -> u64 {
        if self.is_call() {
            self.strike_amount
        } else {
            self.underlying_amount
        }
    }
}

/// Which of the two kinds a `kind` argument names, or an error.
pub fn require_valid_kind(kind: u8) -> Result<()> {
    require!(
        kind == KIND_CALL || kind == KIND_PUT,
        OptionsError::InvalidParameter
    );
    Ok(())
}

/// Split a premium into the venue's fee and the writer's share. The fee
/// rounds up, in the venue's favor, and the writer receives the premium minus
/// the fee: a fee that floored would hand the writer the rounding minor unit
/// on every sale whose premium is not a multiple of the rate. The two shares
/// always sum to the premium. With the rate under 100% the fee never exceeds
/// the premium, but a premium of a single minor unit rounds entirely into the
/// fee.
pub fn split_premium(premium: u64, fee_bps: u16) -> Result<(u64, u64)> {
    // The product of a u64 and a u16 is far below u128::MAX, so the ceiling
    // division cannot overflow.
    let fee = (premium as u128)
        .checked_mul(fee_bps as u128)
        .ok_or(OptionsError::MathOverflow)?
        .div_ceil(BASIS_POINTS_DENOMINATOR as u128);
    let fee = u64::try_from(fee).map_err(|_| OptionsError::MathOverflow)?;
    let to_writer = premium.checked_sub(fee).ok_or(OptionsError::MathOverflow)?;
    Ok((fee, to_writer))
}

/// The holder may exercise while the option has not expired.
pub fn may_exercise(now: i64, expiry: i64) -> bool {
    now < expiry
}

/// The writer may reclaim once the option has expired: the exact complement
/// of `may_exercise`.
pub fn may_reclaim(now: i64, expiry: i64) -> bool {
    now >= expiry
}

/// The custody invariant, asserted after the math in every handler that
/// moves tokens: each vault covers what the market owes. The two arguments
/// are the vault balances the handler's transfers will leave behind.
pub fn check_custody(
    market: &Pda<Account<Market>>,
    underlying_after: u64,
    quote_after: u64,
) -> Result<()> {
    require!(
        underlying_after >= market.underlying_owed(),
        OptionsError::CustodyInvariantViolated
    );
    let quote_owed = market
        .quote_owed()
        .checked_add(market.fees_owed())
        .ok_or(OptionsError::MathOverflow)?;
    require!(
        quote_after >= quote_owed,
        OptionsError::CustodyInvariantViolated
    );
    Ok(())
}

/// Add `amount` to a ledger counter's value `owed` and to the matching
/// projected balance. Returns the counter's new value, for its setter.
pub fn add_owed(owed: u64, balance: &mut u64, amount: u64) -> Result<u64> {
    *balance = balance
        .checked_add(amount)
        .ok_or(OptionsError::MathOverflow)?;
    Ok(owed.checked_add(amount).ok_or(OptionsError::MathOverflow)?)
}

/// Subtract `amount` from a ledger counter's value `owed` and from the
/// matching projected balance. A balance that cannot cover the subtraction is
/// a custody failure. Returns the counter's new value, for its setter.
pub fn sub_owed(owed: u64, balance: &mut u64, amount: u64) -> Result<u64> {
    let owed = owed.checked_sub(amount).ok_or(OptionsError::MathOverflow)?;
    *balance = balance
        .checked_sub(amount)
        .ok_or(OptionsError::CustodyInvariantViolated)?;
    Ok(owed)
}

/// SPL Token's `TransferChecked` instruction index.
const TRANSFER_CHECKED: u8 = 12;

/// Moves `amount` tokens of `mint` from `from` to `to`, with `authority`
/// signing. The Token program refuses the transfer unless `mint` is both
/// accounts' mint and its decimals are the mint's.
///
/// Quasar 0.2.0's `quasar_spl::token` has no `transfer_checked`, so the call
/// is built by hand: the tag, the amount (little-endian `u64`), then the
/// decimals, as `spl_token::instruction::TransferChecked` lays it out. A
/// hand-built call does not tell Quasar that it keeps both token accounts
/// token accounts, so call `reload()` on `from` or `to` before reading either
/// again.
pub fn transfer_checked<'a, F: Wrapper, T: Wrapper, A: Wrapper>(
    token_program: &'a Program<Token>,
    from: &'a mut F,
    mint: &'a InterfaceAccount<Mint>,
    to: &'a mut T,
    authority: &'a A,
    amount: u64,
) -> Cpi<'a, Token, 4, 10> {
    let mut data = [0u8; 10];
    data[0] = TRANSFER_CHECKED;
    data[1..9].copy_from_slice(&amount.to_le_bytes());
    data[9] = mint.decimals();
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

/// A transfer out of a vault, signed by the market account, which is the
/// token authority of both vaults.
pub fn transfer_from_vault<T: Wrapper>(
    token_program: &Program<Token>,
    vault: &mut InterfaceAccount<TokenAccount>,
    mint: &InterfaceAccount<Mint>,
    to: &mut T,
    market: &Pda<Account<Market>>,
    amount: u64,
) -> Result<()> {
    // The market signs with the seeds and bump it stores:
    // ["market", underlying_mint, quote_mint, admin, market_id, bump].
    let underlying_mint = *market.underlying_mint();
    let quote_mint = *market.quote_mint();
    let admin = *market.admin();
    let market_id = market.market_id();
    let signer =
        Market::seeds(&underlying_mint, &quote_mint, &admin, &market_id).with_bump(market.bump());
    transfer_checked(token_program, vault, mint, to, market, amount).invoke_signed(&signer)
}

/// The Associated Token Account program.
pub struct AssociatedTokenProgram;

impl ProgramId for AssociatedTokenProgram {
    const ID: Address = Address::from_str_const("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL");
}

/// The Associated Token Account program's `CreateIdempotent` instruction
/// index.
const CREATE_IDEMPOTENT: u8 = 1;

/// Creates `wallet`'s associated token account for `mint` if it does not
/// exist yet, with `wallet` paying the rent, and otherwise checks that the
/// account there is that associated token account.
///
/// Quasar 0.2.0 has no `associated_token(..)` constraint, so the call to the
/// Associated Token Account program is built by hand, as
/// `spl_associated_token_account::instruction::create_associated_token_account_idempotent`
/// lays it out. That program refuses an address that is not `wallet`'s
/// associated token account for `mint`, and an existing account there whose
/// mint or owner differ.
pub fn create_associated_token_account_idempotent<W: Wrapper>(
    associated_token_program: &Program<AssociatedTokenProgram>,
    wallet: &Signer,
    associated_token_account: &mut W,
    mint: &InterfaceAccount<Mint>,
    system_program: &Program<SystemProgram>,
    token_program: &Program<Token>,
) -> Result<()> {
    // The wallet is both the payer and the owner of the new account, two
    // roles of one call. `CpiAccount::writable` would need the only `&mut`
    // borrow of it, so the payer role uses `CpiAccount::paying`, which takes
    // it by `&`.
    // SAFETY: `paying` asks that the call change only the payer's lamports.
    // The Associated Token Account program takes the rent from the payer
    // through the System Program and changes nothing else of the wallet's.
    let payer = unsafe { CpiAccount::paying(wallet) };
    Cpi::new(
        associated_token_program,
        [
            payer,
            CpiAccount::writable(associated_token_account),
            CpiAccount::readonly(wallet),
            CpiAccount::readonly(mint),
            CpiAccount::readonly(system_program),
            CpiAccount::readonly(token_program),
        ],
        [CREATE_IDEMPOTENT],
    )
    .invoke()
}
