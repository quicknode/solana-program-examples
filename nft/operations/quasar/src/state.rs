use quasar_lang::prelude::*;

/// One per collection created through this program. The program's shared
/// `authority` account is the Metaplex update authority of every collection,
/// so this account records which wallet may use it for a given collection.
#[account(discriminator = 1, set_inner)]
#[seeds(b"collection", mint: Address)]
pub struct Collection {
    /// The wallet that created the collection. Only this wallet may verify an
    /// NFT as a member of it.
    pub authority: Address,
    /// Canonical bump for this PDA.
    pub bump: u8,
}
