//! The basket accounts deposit, withdraw and rebalance take as remaining
//! accounts: a fixed number per asset, for each asset index in order.

use quasar_lang::prelude::*;

use crate::{errors::FundError, state::MAX_ASSETS};

/// The most remaining accounts any instruction takes: five per asset.
const MAX_SLOTS: usize = MAX_ASSETS as usize * 5;

/// The remaining accounts, `N` per asset, read once and kept.
///
/// Quasar 0.2.0's `Remaining` can be iterated only once, and deposit and
/// rebalance read each asset's accounts in two passes (valuation, then the
/// swaps), so the accounts are moved into this array first. Each is an
/// `UncheckedAccount` because one list mixes asset configs, vaults, mints,
/// router rates and price feeds; the handlers check every one by key or with
/// `load_asset_config` before using it.
pub struct BasketAccounts<const N: usize> {
    slots: [Option<UncheckedAccount>; MAX_SLOTS],
    len: usize,
}

impl<const N: usize> BasketAccounts<N> {
    /// Reads every remaining account, refusing more than `N` per asset for
    /// `asset_count` assets, so that no extra account rides along.
    pub fn collect(
        remaining: &mut Remaining<UncheckedAccount>,
        asset_count: usize,
    ) -> Result<Self> {
        let expected = asset_count * N;
        let mut slots = [const { None }; MAX_SLOTS];
        let mut len = 0;
        for account in remaining {
            if len >= expected {
                return Err(FundError::IncompleteAssetAccounts.into());
            }
            slots[len] = Some(account?);
            len += 1;
        }
        Ok(Self { slots, len })
    }

    /// Whether exactly `N` accounts arrived for each of `asset_count` assets.
    pub fn is_complete(&self, asset_count: usize) -> bool {
        self.len == asset_count * N
    }

    /// The `N` accounts of the asset at `index`. A missing one surfaces as
    /// `IncompleteAssetAccounts` when `present` takes it.
    pub fn asset(&mut self, index: usize) -> Result<&mut [Option<UncheckedAccount>; N]> {
        let start = index * N;
        self.slots
            .get_mut(start..start + N)
            .and_then(|slots| slots.try_into().ok())
            .ok_or_else(|| FundError::IncompleteAssetAccounts.into())
    }
}

/// The account in `slot`, or `IncompleteAssetAccounts` if the client passed
/// too few.
pub fn present(slot: &mut Option<UncheckedAccount>) -> Result<&mut UncheckedAccount> {
    slot.as_mut()
        .ok_or_else(|| FundError::IncompleteAssetAccounts.into())
}
