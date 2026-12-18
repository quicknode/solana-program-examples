use {quasar_lang::prelude::*, solana_msg::sol_log};

/// The Pyth Receiver program that owns `PriceUpdateV2` accounts on
/// devnet/mainnet (same constant as the Anchor twin).
pub const PYTH_RECEIVER_PROGRAM_ID: Address =
    Address::from_str_const("rec5EKMGg6MxZYaMdyBfgwp4d5rB9T1VQH5pJv5LtFJ");

/// Maximum allowed age of a price update before it is rejected as stale.
/// Pyth's `publish_time` is a unix timestamp in seconds, so the age check
/// uses unix time rather than slots: seconds are the only freshness signal
/// the price message carries (this mirrors the official
/// `pyth-solana-receiver-sdk`'s `get_price_no_older_than`).
pub const MAXIMUM_PRICE_AGE_SECONDS: i64 = 60;

/// Errors for reading Pyth price updates. Quasar 0.2's `#[error_code]`
/// numbers variants from 6000, the same offset Anchor uses for custom errors.
#[error_code]
pub enum PythExampleError {
    /// The price update account is not owned by the Pyth Receiver program,
    /// so its bytes cannot be trusted as a `PriceUpdateV2`.
    #[msg("the price update is not owned by the Pyth Receiver program")]
    PriceUpdateNotOwnedByPythReceiver,
    /// The price update is older than `MAXIMUM_PRICE_AGE_SECONDS`.
    #[msg("the price update is too old")]
    PriceTooOld,
    /// Computing the price update's age overflowed an i64.
    #[msg("computing the price update's age overflowed")]
    MathOverflow,
    /// The account does not start with the `PriceUpdateV2` discriminator, so
    /// it is some other account of the Pyth Receiver program.
    #[msg("the account is not a PriceUpdateV2")]
    NotAPriceUpdateAccount,
    /// The price update was not verified against a quorum of the guardian
    /// set.
    #[msg("the price update is not fully verified")]
    PriceUpdateNotFullyVerified,
}

/// Anchor's 8-byte discriminator for the Pyth Receiver's `PriceUpdateV2`
/// account: sha256("account:PriceUpdateV2")[..8].
const PRICE_UPDATE_V2_DISCRIMINATOR: [u8; 8] = [34, 241, 35, 99, 157, 126, 244, 205];

/// `verification_level` is a borsh enum. `Full` is the single byte 1.
/// `Partial { num_signatures }` is the byte 0 followed by the signature
/// count, which moves every later field along by one byte.
const VERIFICATION_LEVEL_OFFSET: usize = 40;
const VERIFICATION_LEVEL_FULL: u8 = 1;

/// Byte layout offsets for a fully verified Pyth PriceUpdateV2 account:
///   [0..8]    Anchor discriminator
///   [8..40]   write_authority (Pubkey)
///   [40]      verification_level (borsh enum, 1 = Full)
///   [41..73]  feed_id ([u8; 32])
///   [73..81]  price (i64 LE)
///   [81..89]  conf (u64 LE)
///   [89..93]  exponent (i32 LE)
///   [93..101] publish_time (i64 LE)
const PRICE_OFFSET: usize = 73;
const CONF_OFFSET: usize = 81;
const EXPONENT_OFFSET: usize = 89;
const PUBLISH_TIME_OFFSET: usize = 93;
const MIN_DATA_LEN: usize = 101;

/// Accounts for reading a Pyth PriceUpdateV2 account.
/// Uses `UncheckedAccount` because Quasar does not have a built-in Pyth
/// account type; the `check(...)` constraint below enforces that the
/// account is owned by the Pyth Receiver program, so an attacker cannot
/// substitute an arbitrary account with plausible bytes.
#[derive(Accounts)]
pub struct ReadPriceAccountConstraints {
    /// The Pyth PriceUpdateV2 price update account.
    #[account(check(
        price_update.owner() == &PYTH_RECEIVER_PROGRAM_ID
            @ PythExampleError::PriceUpdateNotOwnedByPythReceiver
    ))]
    pub price_update: UncheckedAccount,
}

#[inline(always)]
pub fn handle_read_price(accounts: &mut ReadPriceAccountConstraints) -> Result<()> {
    let data = accounts.price_update.data();

    if data.len() < MIN_DATA_LEN {
        return Err(ProgramError::InvalidAccountData);
    }

    // The Pyth Receiver owns other kinds of account too. Only a
    // `PriceUpdateV2` has the layout the offsets below assume.
    if data[..PRICE_UPDATE_V2_DISCRIMINATOR.len()] != PRICE_UPDATE_V2_DISCRIMINATOR {
        return Err(PythExampleError::NotAPriceUpdateAccount.into());
    }

    // Anyone can post a price update to the Pyth Receiver with fewer guardian
    // signatures than a quorum. The receiver stores it as `Partial`. Only a
    // `Full` update carries the guardian set's word that the price is real,
    // and only a `Full` update has its fields at the offsets below.
    if data[VERIFICATION_LEVEL_OFFSET] != VERIFICATION_LEVEL_FULL {
        return Err(PythExampleError::PriceUpdateNotFullyVerified.into());
    }

    let _price = i64::from_le_bytes(
        data[PRICE_OFFSET..PRICE_OFFSET + 8]
            .try_into()
            .map_err(|_| ProgramError::InvalidAccountData)?,
    );
    let _conf = u64::from_le_bytes(
        data[CONF_OFFSET..CONF_OFFSET + 8]
            .try_into()
            .map_err(|_| ProgramError::InvalidAccountData)?,
    );
    let _exponent = i32::from_le_bytes(
        data[EXPONENT_OFFSET..EXPONENT_OFFSET + 4]
            .try_into()
            .map_err(|_| ProgramError::InvalidAccountData)?,
    );
    let publish_time = i64::from_le_bytes(
        data[PUBLISH_TIME_OFFSET..PUBLISH_TIME_OFFSET + 8]
            .try_into()
            .map_err(|_| ProgramError::InvalidAccountData)?,
    );

    // Reject stale prices: a price that stopped updating is wrong.
    let now = Clock::get()?.unix_timestamp;
    let price_age_seconds = now
        .checked_sub(publish_time)
        .ok_or(PythExampleError::MathOverflow)?;
    if price_age_seconds > MAXIMUM_PRICE_AGE_SECONDS {
        return Err(PythExampleError::PriceTooOld.into());
    }

    sol_log("Pyth price feed data read successfully.");

    Ok(())
}
