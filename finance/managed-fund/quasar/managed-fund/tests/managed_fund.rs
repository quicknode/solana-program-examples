//! quasar-test integration tests. `fund_setup` drives the manager-side
//! setup (registry, approve asset, fund, add asset) and asserts state.
//! `deposit` is a two-program test: it loads the mock swap router too, wires
//! up rates and a Pyth-shaped price feed, and deposits, checking that the
//! deposit is priced 1:1 on the first deposit and deployed into the basket
//! through the router CPI. `deposit_rejects_price_from_before_a_restart`
//! reuses that setup to show a pre-restart price is refused, and
//! `test_partially_verified_price_rejected` to show a partially verified Pyth
//! update is refused while a fully verified one prices as before.
//! `donation_does_not_inflate_share_price` shows a donation straight into the
//! USDC vault leaves the share price alone, and
//! `deposit_rejects_leg_that_buys_nothing` shows a deposit too small to buy
//! any of the asset is refused.
//! `test_share_price_cannot_be_inflated_through_deposits` runs the inflation
//! attack made through `deposit` itself, `test_deposit_rejects_zero_shares`
//! shows a deposit worth less than one share is refused, and
//! `test_first_deposit_locks_minimum_shares` that a fund's first deposit locks
//! `MINIMUM_SHARES` of itself. The `test_rebalance*` tests run on a two-asset
//! fund (TSLAx 40%, NVDAx 60%) and carry the Anchor suite's names: a stranger
//! rebalances a drifted fund, and a fund at target, drift under the threshold,
//! a repeat call, an over-weight buy side, missing asset accounts and donated
//! tokens are all refused, while a retired asset is sold out.
//! `test_initialize_rejects_threshold_out_of_range` bounds the threshold, and
//! `test_valuation_scales_by_decimals_and_exponent` values an eight-decimal
//! asset priced by an exponent -5 feed and
//! `test_valuation_scales_by_nine_decimals_and_exponent` a nine-decimal one,
//! `test_wide_confidence_price_rejected` shows a feed whose confidence interval
//! is past 1% of its price stops deposit and rebalance but not withdraw, and
//! `test_collect_fees` and `test_collect_fees_rounds_up` mint the manager a
//! year's fee exactly and a day's fee rounded up. The price-feed checks each
//! have a test that asserts the error and that no tokens or shares move:
//! `test_wrong_price_feed_rejected` (another asset's feed, in a deposit and a
//! rebalance), `test_truncated_price_feed_rejected`,
//! `test_non_positive_price_rejected` and `test_stale_price_rejected`. So do
//! the recipient checks: `test_withdraw_rejects_recipient_owned_by_someone_else`,
//! `test_withdraw_rejects_recipient_for_another_mint`,
//! `test_deposit_rejects_share_account_owned_by_someone_else` and
//! `test_collect_fees_rejects_share_account_owned_by_someone_else`.
//!
//! The router's `.so` is read from `../mock-swap-router/target/deploy`, so
//! build the router (`quasar build` in its directory) before these tests.

use {
    harness::*,
    quasar_lang::{
        ProgramError,
        client::{AccountMeta, Instruction},
    },
    quasar_managed_fund::{
        errors::FundError,
        instructions::initialize_fund::{MAX_REBALANCE_THRESHOLD_BPS, MIN_REBALANCE_THRESHOLD_BPS},
        state::{
            AssetConfig, AssetVaultPda, Fund, MAX_ASSETS, MINIMUM_SHARES, Registry, ShareMintPda,
            UsdcVaultPda, read_asset_holdings,
        },
    },
    quasar_test::Test,
};

/// The 0.1.0 harness's fixtures and instruction builders, rebuilt on Quasar
/// 0.2.0's `quasar-test`, so the scenarios below read as they did. Quasar
/// 0.2.0's generated client takes every account in field order (it no longer
/// derives PDAs) and passes remaining accounts read-only, so each builder
/// derives the fund's PDAs and keeps each remaining account's writable flag.
mod harness {
    use {
        quasar_lang::{
            Address, ProgramError,
            client::{AccountMeta, Instruction},
            pda::Seeds,
            sysvar::{Clock, Rent, SysvarData},
            wrapper::ProgramId,
        },
        quasar_managed_fund::{
            ApproveAssetArgs, DepositArgs, ID, InitializeFundArgs, RebalanceArgs, WeightArgs,
            WithdrawArgs,
        },
        quasar_spl::token::Token,
        quasar_test::Test,
        solana_program_option::COption,
        solana_program_pack::Pack,
        spl_token_interface::state::{Account as TokenState, AccountState, Mint as MintState},
        std::cell::Cell,
    };

    pub type Pubkey = Address;

    pub const SPL_TOKEN_PROGRAM_ID: Address = Token::ID;
    pub mod system_program {
        use super::Address;
        pub const ID: Address = Address::new_from_array([0; 32]);
    }
    const SYSVAR_OWNER: Address =
        Address::from_str_const("Sysvar1111111111111111111111111111111111111");
    const WALLET_LAMPORTS: u64 = 10_000_000_000;

    /// The program and classic SPL Token. The System Program and the Clock and
    /// Rent sysvars are always there.
    pub fn new_test() -> Test {
        let mut test = Test::new(ID, "quasar_managed_fund");
        test.add_elf(Token::ID, Test::spl_token_elf());
        test
    }

    thread_local! {
        static NEXT_KEY: Cell<u64> = const { Cell::new(1) };
    }

    /// A key no constant in the tests uses.
    fn unique_key() -> Address {
        let n = NEXT_KEY.with(|next| {
            let n = next.get();
            next.set(n + 1);
            n
        });
        let mut bytes = [0xA5; 32];
        bytes[..8].copy_from_slice(&n.to_le_bytes());
        Address::new_from_array(bytes)
    }

    /// Something `World::add` puts in the test, returning its key.
    pub trait Fixture {
        fn install(self, test: &mut Test) -> Address;
    }

    pub struct Wallet(Option<Address>);

    impl Wallet {
        pub fn new() -> Self {
            Self(None)
        }

        pub fn at(self, key: Address) -> Self {
            Self(Some(key))
        }
    }

    impl Fixture for Wallet {
        fn install(self, test: &mut Test) -> Address {
            let key = self.0.unwrap_or_else(unique_key);
            test.set(key, system_program::ID, WALLET_LAMPORTS, vec![]);
            key
        }
    }

    pub struct Mint {
        key: Option<Address>,
        authority: Address,
        decimals: u8,
    }

    impl Mint {
        pub fn new(authority: Address) -> Self {
            Self {
                key: None,
                authority,
                decimals: 6,
            }
        }

        pub fn at(self, key: Address) -> Self {
            Self {
                key: Some(key),
                ..self
            }
        }

        pub fn decimals(self, decimals: u8) -> Self {
            Self { decimals, ..self }
        }
    }

    impl Fixture for Mint {
        fn install(self, test: &mut Test) -> Address {
            let key = self.key.unwrap_or_else(unique_key);
            let mut data = vec![0; MintState::LEN];
            MintState {
                mint_authority: COption::Some(self.authority),
                supply: 0,
                decimals: self.decimals,
                is_initialized: true,
                freeze_authority: COption::None,
            }
            .pack_into_slice(&mut data);
            let lamports = test.rent(MintState::LEN);
            test.set(key, Token::ID, lamports, data);
            key
        }
    }

    pub struct TokenAccount {
        key: Option<Address>,
        mint: Address,
        owner: Address,
        amount: u64,
    }

    impl TokenAccount {
        pub fn new(mint: Address, owner: Address) -> Self {
            Self {
                key: None,
                mint,
                owner,
                amount: 0,
            }
        }

        pub fn at(self, key: Address) -> Self {
            Self {
                key: Some(key),
                ..self
            }
        }

        pub fn amount(self, amount: u64) -> Self {
            Self { amount, ..self }
        }
    }

    impl Fixture for TokenAccount {
        fn install(self, test: &mut Test) -> Address {
            let key = self.key.unwrap_or_else(unique_key);
            let mut data = vec![0; TokenState::LEN];
            TokenState {
                mint: self.mint,
                owner: self.owner,
                amount: self.amount,
                state: AccountState::Initialized,
                ..TokenState::default()
            }
            .pack_into_slice(&mut data);
            let lamports = test.rent(TokenState::LEN);
            test.set(key, Token::ID, lamports, data);
            key
        }
    }

    /// Another program, from its ELF.
    pub struct Program<'a>(Address, &'a [u8]);

    impl<'a> Program<'a> {
        pub fn new(id: Address, elf: &'a [u8]) -> Self {
            Self(id, elf)
        }
    }

    impl Fixture for Program<'_> {
        fn install(self, test: &mut Test) -> Address {
            test.add_elf(self.0, self.1);
            self.0
        }
    }

    /// A raw account.
    pub struct Account {
        key: Address,
        owner: Address,
        lamports: u64,
        data: Vec<u8>,
    }

    impl Account {
        pub fn new(key: Address, owner: Address, lamports: u64, data: Vec<u8>) -> Self {
            Self {
                key,
                owner,
                lamports,
                data,
            }
        }
    }

    /// An instruction's result, with the test it ran in, so balances can be
    /// asserted in a chain.
    pub struct Outcome<'t> {
        test: &'t Test,
        outcome: quasar_test::Outcome,
    }

    impl Outcome<'_> {
        pub fn succeeds(self) -> Self {
            Self {
                outcome: self.outcome.succeeds(),
                ..self
            }
        }

        pub fn fails(self, expected: impl Into<ProgramError>) -> Self {
            Self {
                outcome: self.outcome.fails(expected),
                ..self
            }
        }

        pub fn fails_with(self, expected: impl Into<ProgramError>) -> Self {
            self.fails(expected)
        }

        pub fn is_ok(&self) -> bool {
            self.outcome.is_ok()
        }

        pub fn has_tokens(self, key: Address, amount: u64) -> Self {
            assert_eq!(self.test.tokens(key), amount, "token balance of {key}");
            self
        }
    }

    pub trait World {
        fn add(&mut self, fixture: impl Fixture) -> Address;
        fn set_account(&mut self, account: Account);
        fn send(&mut self, instruction: impl Into<Instruction>) -> Outcome<'_>;
        fn derive_pda<const N: usize>(&self, seeds: Seeds<'_, N>) -> Address;
        fn tokens(&self, key: Address) -> u64;
        fn warp_to_timestamp(&mut self, unix_timestamp: i64);
    }

    impl World for Test {
        fn add(&mut self, fixture: impl Fixture) -> Address {
            fixture.install(self)
        }

        fn set_account(&mut self, account: Account) {
            self.set(account.key, account.owner, account.lamports, account.data);
        }

        /// Runs the instruction. Every account it names must exist in the
        /// test, so the accounts it will create start as empty system
        /// accounts.
        fn send(&mut self, instruction: impl Into<Instruction>) -> Outcome<'_> {
            let instruction = instruction.into();
            let known: Vec<Address> = self.state().into_iter().map(|(key, ..)| key).collect();
            let skip = [
                Rent::ID,
                Clock::ID,
                Token::ID,
                system_program::ID,
                instruction.program_id,
            ];
            for meta in &instruction.accounts {
                if meta.is_writable && !known.contains(&meta.pubkey) && !skip.contains(&meta.pubkey)
                {
                    self.set(meta.pubkey, system_program::ID, 0, vec![]);
                }
            }
            let outcome = self.run(instruction);
            Outcome {
                test: self,
                outcome,
            }
        }

        fn derive_pda<const N: usize>(&self, seeds: Seeds<'_, N>) -> Address {
            seeds.canonical(&ID).unwrap().0
        }

        fn tokens(&self, key: Address) -> u64 {
            TokenState::unpack(self.data(&key))
                .unwrap_or_else(|error| panic!("{key} is not a token account: {error}"))
                .amount
        }

        /// Pins the Clock sysvar account at `unix_timestamp`. Clock's layout
        /// is the raw little-endian fields: slot, epoch_start_timestamp,
        /// epoch, leader_schedule_epoch, unix_timestamp.
        fn warp_to_timestamp(&mut self, unix_timestamp: i64) {
            let mut data = Vec::with_capacity(40);
            data.extend_from_slice(&1u64.to_le_bytes());
            data.extend_from_slice(&0i64.to_le_bytes());
            data.extend_from_slice(&0u64.to_le_bytes());
            data.extend_from_slice(&0u64.to_le_bytes());
            data.extend_from_slice(&unix_timestamp.to_le_bytes());
            self.set(Clock::ID, SYSVAR_OWNER, 1_169_280, data);
        }
    }

    fn pda(seeds: &[&[u8]]) -> Address {
        Address::find_program_address(seeds, &ID).0
    }

    fn registry(authority: &Address) -> Address {
        pda(&[b"registry", authority.as_ref()])
    }

    fn fund(index: u64) -> Address {
        pda(&[b"fund", &index.to_le_bytes()])
    }

    fn of_fund(seed: &[u8], fund: &Address) -> Address {
        pda(&[seed, fund.as_ref()])
    }

    /// Appends the remaining accounts with their own writable flags: the
    /// generated client would pass them all read-only.
    fn with_remaining(mut instruction: Instruction, remaining: Vec<AccountMeta>) -> Instruction {
        let start = instruction.accounts.len() - remaining.len();
        for (meta, wanted) in instruction.accounts[start..].iter_mut().zip(&remaining) {
            assert_eq!(meta.pubkey, wanted.pubkey);
            meta.is_writable = wanted.is_writable;
        }
        instruction
    }

    fn keys(remaining: &[AccountMeta]) -> Vec<Address> {
        remaining.iter().map(|meta| meta.pubkey).collect()
    }

    pub struct InitializeRegistryInstruction {
        pub authority: Address,
    }

    impl From<InitializeRegistryInstruction> for Instruction {
        fn from(ix: InitializeRegistryInstruction) -> Self {
            quasar_managed_fund::initialize_registry::instruction(
                (
                    ix.authority,
                    registry(&ix.authority),
                    Rent::ID,
                    system_program::ID,
                ),
                (),
            )
        }
    }

    pub struct ApproveAssetInstruction {
        pub authority: Address,
        pub asset_mint: Address,
        pub price_feed: Address,
    }

    impl From<ApproveAssetInstruction> for Instruction {
        fn from(ix: ApproveAssetInstruction) -> Self {
            let registry = registry(&ix.authority);
            let approved = pda(&[b"approved_asset", registry.as_ref(), ix.asset_mint.as_ref()]);
            quasar_managed_fund::approve_asset::instruction(
                (
                    ix.authority,
                    registry,
                    ix.asset_mint,
                    approved,
                    Rent::ID,
                    system_program::ID,
                ),
                ApproveAssetArgs {
                    price_feed: ix.price_feed,
                },
            )
        }
    }

    pub struct InitializeFundInstruction {
        pub manager: Address,
        pub usdc_mint: Address,
        pub registry: Address,
        pub index: u64,
        pub fee_bps: u16,
        pub max_slippage_bps: u16,
        pub rebalance_threshold_bps: u16,
        pub swap_router: Address,
    }

    impl From<InitializeFundInstruction> for Instruction {
        fn from(ix: InitializeFundInstruction) -> Self {
            let fund = fund(ix.index);
            quasar_managed_fund::initialize_fund::instruction(
                (
                    ix.manager,
                    ix.usdc_mint,
                    ix.registry,
                    fund,
                    of_fund(b"share_mint", &fund),
                    of_fund(b"usdc_vault", &fund),
                    Rent::ID,
                    Token::ID,
                    system_program::ID,
                ),
                InitializeFundArgs {
                    index: ix.index,
                    fee_bps: ix.fee_bps,
                    max_slippage_bps: ix.max_slippage_bps,
                    rebalance_threshold_bps: ix.rebalance_threshold_bps,
                    swap_router: ix.swap_router,
                },
            )
        }
    }

    pub struct AddAssetInstruction {
        pub manager: Address,
        pub fund_index_seed: u64,
        pub registry: Address,
        pub asset_mint: Address,
        pub fund_asset_count_seed: u8,
        pub weight_bps: u16,
    }

    impl From<AddAssetInstruction> for Instruction {
        fn from(ix: AddAssetInstruction) -> Self {
            let fund = fund(ix.fund_index_seed);
            let index = [ix.fund_asset_count_seed];
            quasar_managed_fund::add_asset::instruction(
                (
                    ix.manager,
                    fund,
                    ix.registry,
                    ix.asset_mint,
                    pda(&[
                        b"approved_asset",
                        ix.registry.as_ref(),
                        ix.asset_mint.as_ref(),
                    ]),
                    pda(&[b"asset", fund.as_ref(), &index]),
                    pda(&[b"asset_vault", fund.as_ref(), &index]),
                    Rent::ID,
                    Token::ID,
                    system_program::ID,
                ),
                WeightArgs {
                    weight_bps: ix.weight_bps,
                },
            )
        }
    }

    pub struct SetWeightInstruction {
        pub manager: Address,
        pub fund_index_seed: u64,
        pub asset_config_index_seed: u8,
        pub weight_bps: u16,
    }

    impl From<SetWeightInstruction> for Instruction {
        fn from(ix: SetWeightInstruction) -> Self {
            let fund = fund(ix.fund_index_seed);
            quasar_managed_fund::set_weight::instruction(
                (
                    ix.manager,
                    fund,
                    pda(&[b"asset", fund.as_ref(), &[ix.asset_config_index_seed]]),
                ),
                WeightArgs {
                    weight_bps: ix.weight_bps,
                },
            )
        }
    }

    pub struct DepositInstruction {
        pub depositor: Address,
        pub fund_index_seed: u64,
        pub usdc_mint: Address,
        pub depositor_usdc_account: Address,
        pub depositor_share_account: Address,
        pub router_config: Address,
        pub router_usdc_treasury: Address,
        pub swap_router_program: Address,
        pub usdc_amount: u64,
        pub minimum_shares: u64,
        pub remaining_accounts: Vec<AccountMeta>,
    }

    impl From<DepositInstruction> for Instruction {
        fn from(ix: DepositInstruction) -> Self {
            let fund = fund(ix.fund_index_seed);
            let instruction = quasar_managed_fund::deposit::instruction(
                (
                    ix.depositor,
                    fund,
                    of_fund(b"share_mint", &fund),
                    ix.usdc_mint,
                    ix.depositor_usdc_account,
                    ix.depositor_share_account,
                    of_fund(b"usdc_vault", &fund),
                    ix.router_config,
                    ix.router_usdc_treasury,
                    ix.swap_router_program,
                    Token::ID,
                    system_program::ID,
                    keys(&ix.remaining_accounts),
                ),
                DepositArgs {
                    usdc_amount: ix.usdc_amount,
                    minimum_shares: ix.minimum_shares,
                },
            );
            with_remaining(instruction, ix.remaining_accounts)
        }
    }

    pub struct CollectFeesInstruction {
        pub manager: Address,
        pub fund_index_seed: u64,
        pub manager_share_account: Address,
        pub payer: Address,
    }

    impl From<CollectFeesInstruction> for Instruction {
        fn from(ix: CollectFeesInstruction) -> Self {
            let fund = fund(ix.fund_index_seed);
            quasar_managed_fund::collect_fees::instruction(
                (
                    ix.manager,
                    fund,
                    of_fund(b"share_mint", &fund),
                    ix.manager_share_account,
                    ix.payer,
                    Token::ID,
                ),
                (),
            )
        }
    }

    pub struct WithdrawInstruction {
        pub user: Address,
        pub fund_index_seed: u64,
        pub usdc_mint: Address,
        pub user_share_account: Address,
        pub user_usdc_account: Address,
        pub shares_to_burn: u64,
        pub min_usdc_out: u64,
        pub remaining_accounts: Vec<AccountMeta>,
    }

    impl From<WithdrawInstruction> for Instruction {
        fn from(ix: WithdrawInstruction) -> Self {
            let fund = fund(ix.fund_index_seed);
            let instruction = quasar_managed_fund::withdraw::instruction(
                (
                    ix.user,
                    fund,
                    of_fund(b"share_mint", &fund),
                    ix.usdc_mint,
                    ix.user_share_account,
                    ix.user_usdc_account,
                    of_fund(b"usdc_vault", &fund),
                    Token::ID,
                    system_program::ID,
                    keys(&ix.remaining_accounts),
                ),
                WithdrawArgs {
                    shares_to_burn: ix.shares_to_burn,
                    min_usdc_out: ix.min_usdc_out,
                },
            );
            with_remaining(instruction, ix.remaining_accounts)
        }
    }

    pub struct RebalanceInstruction {
        pub caller: Address,
        pub fund_index_seed: u64,
        pub usdc_mint: Address,
        pub router_config: Address,
        pub router_usdc_treasury: Address,
        pub swap_router_program: Address,
        pub sell_index: u8,
        pub buy_index: u8,
        pub remaining_accounts: Vec<AccountMeta>,
    }

    impl From<RebalanceInstruction> for Instruction {
        fn from(ix: RebalanceInstruction) -> Self {
            let fund = fund(ix.fund_index_seed);
            let instruction = quasar_managed_fund::rebalance::instruction(
                (
                    ix.caller,
                    fund,
                    ix.usdc_mint,
                    of_fund(b"usdc_vault", &fund),
                    ix.router_config,
                    ix.router_usdc_treasury,
                    ix.swap_router_program,
                    Token::ID,
                    system_program::ID,
                    keys(&ix.remaining_accounts),
                ),
                RebalanceArgs {
                    sell_index: ix.sell_index,
                    buy_index: ix.buy_index,
                },
            );
            with_remaining(instruction, ix.remaining_accounts)
        }
    }
}

const USDC_DECIMALS: u8 = 6;
/// The single-asset fund's asset shares USDC's six decimals, so one of its
/// minor units is priced in whole USDC minor units (250 at `RATE`), which the
/// donation and dust tests lean on.
const SINGLE_ASSET_DECIMALS: u8 = 6;
/// One whole six-decimal token, in minor units.
const ONE_TOKEN: u64 = 1_000_000;
/// TSLAx and NVDAx carry the eight decimals the real tokens have. The fund
/// reads each mint's decimals rather than assuming USDC's six, so every
/// two-asset amount below is in eight-decimal minor units while shares and USDC
/// stay in six.
const ASSET_DECIMALS: u8 = 8;
const SECONDS_PER_YEAR: i64 = 31_536_000;
const SECONDS_PER_DAY: i64 = 86_400;
const FEE_BPS: u16 = 100;
const MAX_SLIPPAGE_BPS: u16 = 100;
const REBALANCE_THRESHOLD_BPS: u16 = 200; // two percentage points

// Router program (loaded for the deposit test).
const ROUTER_ID_STR: &str = "SWPR8Rk3aq3DrDGLdaANq7xCMnXoUFUJWJJmCWxc8Jm";
const RATE: u64 = 250_000_000; // router USDC minor units per whole token
const NOW: i64 = 1_000; // fixed clock for the deposit test
const FUND_INDEX: u64 = 0;
/// Shares a fund's first deposit counts in the supply and mints to nobody.
const LOCKED_SHARES: u64 = MINIMUM_SHARES;
/// The mock router's `SlippageExceeded`: its errors start at 6000 and this is
/// the second.
const ROUTER_SLIPPAGE_EXCEEDED: u32 = 6001;

// Deterministic addresses.
const AUTHORITY: Pubkey = Pubkey::new_from_array([1; 32]);
const MANAGER: Pubkey = Pubkey::new_from_array([2; 32]);
const DEPOSITOR: Pubkey = Pubkey::new_from_array([3; 32]);
const USDC_MINT: Pubkey = Pubkey::new_from_array([4; 32]);
const ASSET_MINT: Pubkey = Pubkey::new_from_array([5; 32]);
const PRICE_FEED: Pubkey = Pubkey::new_from_array([6; 32]);
const DEPOSITOR_USDC: Pubkey = Pubkey::new_from_array([7; 32]);
const DEPOSITOR_SHARE: Pubkey = Pubkey::new_from_array([8; 32]);
const FEED_OWNER: Pubkey = Pubkey::new_from_array([9; 32]);
const ATTACKER: Pubkey = Pubkey::new_from_array([11; 32]);
const ATTACKER_USDC: Pubkey = Pubkey::new_from_array([12; 32]);
const ATTACKER_SHARE: Pubkey = Pubkey::new_from_array([13; 32]);
const ATTACKER_ASSET: Pubkey = Pubkey::new_from_array([14; 32]);
const VICTIM: Pubkey = Pubkey::new_from_array([15; 32]);
const VICTIM_USDC: Pubkey = Pubkey::new_from_array([16; 32]);
const VICTIM_SHARE: Pubkey = Pubkey::new_from_array([17; 32]);
const VICTIM_ASSET: Pubkey = Pubkey::new_from_array([18; 32]);

fn router_id() -> Pubkey {
    ROUTER_ID_STR.parse().unwrap()
}

// Router PDAs (owned by the router program, so derived manually).
fn router_config_pda() -> Pubkey {
    Pubkey::find_program_address(&[b"router_config"], &router_id()).0
}
fn router_treasury_pda() -> Pubkey {
    Pubkey::find_program_address(&[b"treasury"], &router_id()).0
}
fn router_rate_pda(mint: &Pubkey) -> Pubkey {
    Pubkey::find_program_address(&[b"rate", mint.as_ref()], &router_id()).0
}

// A Pyth PriceUpdateV2-shaped account: the `verification_level` tag at offset
// 40 (1, `Full`), `price` (i64) at offset 73, `conf` (u64) at offset 81,
// `exponent` (i32) at offset 89, `publish_time` (i64) at offset 93,
// `posted_slot` (u64) at offset 125. The program reads only those six fields. Posted at slot 1, with the -8 exponent of Pyth's crypto USD
// feeds and a zero confidence interval.
fn add_pyth_feed(test: &mut Test, price: i64, publish_time: i64) {
    add_pyth_feed_posted_at(test, price, publish_time, 1);
}

// The same feed, as if Pyth posted it in `posted_slot`.
fn add_pyth_feed_posted_at(test: &mut Test, price: i64, publish_time: i64, posted_slot: u64) {
    write_price_feed(test, PRICE_FEED, price, -8, publish_time, posted_slot);
}

/// Write a Pyth feed with its own exponent: Pyth's US equity feeds use -5.
fn write_price_feed(
    test: &mut Test,
    feed: Pubkey,
    price: i64,
    exponent: i32,
    publish_time: i64,
    posted_slot: u64,
) {
    write_price_feed_with_confidence(test, feed, price, 0, exponent, publish_time, posted_slot);
}

/// Write a Pyth feed with its own confidence interval, in the price's units.
fn write_price_feed_with_confidence(
    test: &mut Test,
    feed: Pubkey,
    price: i64,
    confidence: u64,
    exponent: i32,
    publish_time: i64,
    posted_slot: u64,
) {
    let mut data = vec![0u8; 200];
    data[40] = 1; // VerificationLevel::Full
    data[73..81].copy_from_slice(&price.to_le_bytes());
    data[81..89].copy_from_slice(&confidence.to_le_bytes());
    data[89..93].copy_from_slice(&exponent.to_le_bytes());
    data[93..101].copy_from_slice(&publish_time.to_le_bytes());
    data[125..133].copy_from_slice(&posted_slot.to_le_bytes());
    write_price_feed_account(test, feed, data);
}

/// Store `data` as a Pyth price account at `feed`.
fn write_price_feed_account(test: &mut Test, feed: Pubkey, data: Vec<u8>) {
    test.set_account(Account::new(feed, FEED_OWNER, 1_000_000, data));
}

/// Write the single-asset fund's feed as a partially verified update, laid out
/// as Pyth's receiver writes one: `verification_level` is
/// `Partial { num_signatures }`, tag 0 at offset 40 then the signature count at
/// 41, so every later field sits one byte further along than in a fully
/// verified update.
fn add_partially_verified_pyth_feed(
    test: &mut Test,
    price: i64,
    publish_time: i64,
    num_signatures: u8,
) {
    let mut data = vec![0u8; 201];
    data[40] = 0; // VerificationLevel::Partial
    data[41] = num_signatures;
    data[74..82].copy_from_slice(&price.to_le_bytes());
    data[90..94].copy_from_slice(&(-8i32).to_le_bytes());
    data[94..102].copy_from_slice(&publish_time.to_le_bytes());
    data[126..134].copy_from_slice(&1u64.to_le_bytes());
    write_price_feed_account(test, PRICE_FEED, data);
}

/// Pin the LastRestartSlot sysvar account, simulating a cluster restart at
/// `slot`: prices posted at or before it must be rejected until Pyth posts
/// again. The sysvar's whole data is one little-endian u64.
fn set_last_restart_slot(test: &mut Test, slot: u64) {
    let sysvar_id: Pubkey = "SysvarLastRestartS1ot1111111111111111111111"
        .parse()
        .unwrap();
    let sysvar_owner: Pubkey = "Sysvar1111111111111111111111111111111111111"
        .parse()
        .unwrap();
    test.set_account(Account::new(
        sysvar_id,
        sysvar_owner,
        1_169_280,
        slot.to_le_bytes().to_vec(),
    ));
}

/// The fund-side PDAs the assertions read.
struct Pdas {
    fund: Pubkey,
    asset_config: Pubkey,
    vault_asset: Pubkey,
    vault_usdc: Pubkey,
    share_mint: Pubkey,
}

fn pdas(test: &Test) -> Pdas {
    let fund = test.derive_pda(Fund::seeds(&FUND_INDEX));
    Pdas {
        fund,
        asset_config: test.derive_pda(AssetConfig::seeds(&fund, &0)),
        vault_asset: test.derive_pda(AssetVaultPda::seeds(&fund, &0)),
        vault_usdc: test.derive_pda(UsdcVaultPda::seeds(&fund)),
        share_mint: test.derive_pda(ShareMintPda::seeds(&fund)),
    }
}

/// Registry + approved asset + fund + one basket asset at 100% weight.
fn setup_fund(test: &mut Test, asset_mint_authority: Pubkey) {
    test.add(Wallet::new().at(AUTHORITY));
    test.add(Wallet::new().at(MANAGER));
    test.add(Mint::new(AUTHORITY).at(USDC_MINT).decimals(USDC_DECIMALS));
    test.add(
        Mint::new(asset_mint_authority)
            .at(ASSET_MINT)
            .decimals(SINGLE_ASSET_DECIMALS),
    );

    let registry = test.derive_pda(Registry::seeds(&AUTHORITY));

    test.send(InitializeRegistryInstruction {
        authority: AUTHORITY,
    })
    .succeeds();
    test.send(ApproveAssetInstruction {
        authority: AUTHORITY,
        asset_mint: ASSET_MINT,
        price_feed: PRICE_FEED,
    })
    .succeeds();
    test.send(InitializeFundInstruction {
        manager: MANAGER,
        usdc_mint: USDC_MINT,
        registry,
        index: FUND_INDEX,
        fee_bps: FEE_BPS,
        max_slippage_bps: MAX_SLIPPAGE_BPS,
        rebalance_threshold_bps: REBALANCE_THRESHOLD_BPS,
        swap_router: router_id(),
    })
    .succeeds();
    test.send(AddAssetInstruction {
        manager: MANAGER,
        fund_index_seed: FUND_INDEX,
        registry,
        asset_mint: ASSET_MINT,
        fund_asset_count_seed: 0,
        weight_bps: 10_000,
    })
    .succeeds();
}

#[test]
fn fund_setup_records_the_basket() {
    let test = &mut new_test();
    setup_fund(test, AUTHORITY);
    let w = pdas(test);

    let fund = test.read::<Fund>(&w.fund);
    assert_eq!(fund.asset_count, 1, "asset_count");
    assert_eq!(fund.total_weight_bps, 10_000, "total_weight_bps");

    let asset_config = test.read::<AssetConfig>(&w.asset_config);
    assert_eq!(asset_config.weight_bps, 10_000, "weight_bps");
    assert_eq!(asset_config.mint, ASSET_MINT, "asset mint");
    assert_eq!(
        asset_config.price_feed, PRICE_FEED,
        "price feed copied from registry"
    );
}

// Asset priced 250 USDC/token: Pyth price = 250 * 10^8 at exponent -8, so with
// six-decimal USDC and asset, asset_value = amount * price / 10^8 gives 250 USDC
// minor units per asset minor unit.
const PYTH_PRICE: i64 = 250 * 100_000_000;
const DEPOSIT: u64 = 1_000_000; // 1 USDC

/// Load the router, set up a single-asset fund, fund the depositor, and
/// initialize the router with the asset's rate. Leaves the Pyth feed to the
/// caller.
fn setup_deposit(test: &mut Test) -> Pdas {
    load_router(test);

    // The router config account is the asset mint's mint authority, so the
    // router can mint it on swap.
    setup_fund(test, router_config_pda());
    let w = pdas(test);

    test.add(Wallet::new().at(DEPOSITOR));

    // Depositor token accounts (share account created up front).
    test.add(
        TokenAccount::new(USDC_MINT, DEPOSITOR)
            .at(DEPOSITOR_USDC)
            .amount(DEPOSIT),
    );
    test.add(TokenAccount::new(w.share_mint, DEPOSITOR).at(DEPOSITOR_SHARE));

    initialize_router(test);
    set_router_rate(test, ASSET_MINT, RATE);

    w
}

/// Load the router program and pin the clock (the router's own builders live
/// in the sibling crate, so its instructions here are hand-built).
fn load_router(test: &mut Test) {
    // Runtime read (NOT include_bytes!): quasar-test auto-loads only this
    // program's .so; the sibling router program is added explicitly.
    let router_elf =
        std::fs::read("../mock-swap-router/target/deploy/quasar_mock_swap_router.so").unwrap();
    test.add(Program::new(router_id(), &router_elf));
    test.warp_to_timestamp(NOW);
}

fn rent_id() -> Pubkey {
    "SysvarRent111111111111111111111111111111111"
        .parse()
        .unwrap()
}

/// The loader that owns every upgradeable program and its `ProgramData`
/// account.
const UPGRADEABLE_LOADER_ID: Pubkey =
    Pubkey::from_str_const("BPFLoaderUpgradeab1e11111111111111111111111");

/// The `ProgramData` account the loader keeps for the router program.
fn router_program_data_address() -> Pubkey {
    Pubkey::find_program_address(&[router_id().as_ref()], &UPGRADEABLE_LOADER_ID).0
}

/// Initialize the router with `USDC_MINT` as its USDC. `AUTHORITY` deployed
/// the router, so it is the router's upgrade authority and the only wallet
/// that can create the router config. This installs the router's
/// `ProgramData` account naming it, as a real deploy by that wallet would:
/// a 4-byte tag, an 8-byte slot, a 1-byte "has authority" flag, then the
/// authority's address.
fn initialize_router(test: &mut Test) {
    let mut program_data = vec![3, 0, 0, 0];
    program_data.extend_from_slice(&0u64.to_le_bytes());
    program_data.push(1);
    program_data.extend_from_slice(AUTHORITY.as_ref());
    test.set_account(Account::new(
        router_program_data_address(),
        UPGRADEABLE_LOADER_ID,
        1_000_000_000,
        program_data,
    ));
    test.send(Instruction {
        program_id: router_id(),
        accounts: vec![
            AccountMeta::new(AUTHORITY, true),
            AccountMeta::new_readonly(USDC_MINT, false),
            AccountMeta::new(router_config_pda(), false),
            AccountMeta::new_readonly(router_program_data_address(), false),
            AccountMeta::new_readonly(rent_id(), false),
            AccountMeta::new_readonly(SPL_TOKEN_PROGRAM_ID, false),
            AccountMeta::new_readonly(system_program::ID, false),
        ],
        data: vec![0u8],
    })
    .succeeds();
}

/// Set (or reset) the router's rate for `mint`, in USDC minor units per whole
/// token. The first call also creates the router's USDC treasury.
fn set_router_rate(test: &mut Test, mint: Pubkey, rate: u64) {
    let mut set_rate_data = vec![1u8];
    set_rate_data.extend_from_slice(&rate.to_le_bytes());
    test.send(Instruction {
        program_id: router_id(),
        accounts: vec![
            AccountMeta::new(AUTHORITY, true),
            AccountMeta::new_readonly(router_config_pda(), false),
            AccountMeta::new_readonly(mint, false),
            AccountMeta::new_readonly(USDC_MINT, false),
            AccountMeta::new(router_rate_pda(&mint), false),
            AccountMeta::new(router_treasury_pda(), false),
            AccountMeta::new_readonly(rent_id(), false),
            AccountMeta::new_readonly(SPL_TOKEN_PROGRAM_ID, false),
            AccountMeta::new_readonly(system_program::ID, false),
        ],
        data: set_rate_data,
    })
    .succeeds();
}

/// Deposit `DEPOSIT` USDC, the fund's first deposit, so the depositor is minted
/// all of it but the locked shares: declared accounts, then remaining accounts per
/// basket asset (asset_config, vault_asset, asset_mint, asset_rate, price_feed).
fn send_deposit<'t>(test: &'t mut Test, w: &Pdas) -> Outcome<'t> {
    test.send(DepositInstruction {
        depositor: DEPOSITOR,
        fund_index_seed: FUND_INDEX,
        usdc_mint: USDC_MINT,
        depositor_usdc_account: DEPOSITOR_USDC,
        depositor_share_account: DEPOSITOR_SHARE,
        router_config: router_config_pda(),
        router_usdc_treasury: router_treasury_pda(),
        swap_router_program: router_id(),
        usdc_amount: DEPOSIT,
        minimum_shares: DEPOSIT - LOCKED_SHARES,
        remaining_accounts: vec![
            AccountMeta::new_readonly(w.asset_config, false),
            AccountMeta::new(w.vault_asset, false),
            AccountMeta::new(ASSET_MINT, false),
            AccountMeta::new_readonly(router_rate_pda(&ASSET_MINT), false),
            AccountMeta::new_readonly(PRICE_FEED, false),
        ],
    })
}

/// Two-program deposit: set up the router + a single-asset fund, then
/// deposit USDC. The first deposit is priced 1:1: the supply is the whole
/// deposit, of which `LOCKED_SHARES` are minted to nobody, and the whole amount
/// is deployed into the asset through the router CPI.
#[test]
fn deposit_mints_shares_and_deploys_into_the_basket() {
    let test = &mut new_test();
    let w = setup_deposit(test);
    add_pyth_feed(test, PYTH_PRICE, NOW);

    const ASSET_OUT: u64 = DEPOSIT * ONE_TOKEN / RATE; // 4,000

    send_deposit(test, &w)
        .succeeds()
        // First deposit is priced 1:1 with USDC, less the locked shares.
        .has_tokens(DEPOSITOR_SHARE, DEPOSIT - LOCKED_SHARES)
        // The deposit was deployed into the asset via the router.
        .has_tokens(w.vault_asset, ASSET_OUT)
        .has_tokens(DEPOSITOR_USDC, 0)
        .has_tokens(router_treasury_pda(), DEPOSIT)
        // All USDC was swapped out of the vault into the asset.
        .has_tokens(w.vault_usdc, 0);
    let fund = test.read::<Fund>(&w.fund);
    assert_eq!(fund.total_shares, DEPOSIT, "total_shares");
}

/// Under Alpenglow the Clock's unix_timestamp may only advance by up to twice
/// the slot time elapsed since the parent block, so after a halt it trails real
/// time and a price published just before the halt still passes the 60-second
/// staleness check. The fund must reject any price posted at or before the
/// restart slot until Pyth posts again.
#[test]
fn deposit_rejects_price_from_before_a_restart() {
    let test = &mut new_test();
    let w = setup_deposit(test);

    // The feed is posted at slot 1 and stamped `NOW`, so it is fresh by the
    // 60-second bound, but the cluster restarted at slot 3: only the restart
    // check can catch it.
    add_pyth_feed(test, PYTH_PRICE, NOW);
    set_last_restart_slot(test, 3);
    send_deposit(test, &w).fails_with(FundError::PricePredatesRestart);

    // Pyth posting again after the restart (slot 4) reopens the fund.
    add_pyth_feed_posted_at(test, PYTH_PRICE, NOW, 4);
    send_deposit(test, &w)
        .succeeds()
        .has_tokens(DEPOSITOR_SHARE, DEPOSIT - LOCKED_SHARES);
}

/// The fund reads a Pyth update at fixed offsets that assume a fully verified
/// one. A partially verified update, signed by two of the five signers, is
/// refused with `PriceNotFullyVerified` rather than read a byte off. Rewritten
/// as fully verified at the same price, the same deposit prices exactly as
/// `deposit_mints_shares_and_deploys_into_the_basket` does.
#[test]
fn test_partially_verified_price_rejected() {
    let test = &mut new_test();
    let w = setup_deposit(test);

    add_partially_verified_pyth_feed(test, PYTH_PRICE, NOW, 2);
    send_deposit(test, &w).fails_with(FundError::PriceNotFullyVerified);

    const ASSET_OUT: u64 = DEPOSIT * ONE_TOKEN / RATE; // 4,000

    add_pyth_feed(test, PYTH_PRICE, NOW);
    send_deposit(test, &w)
        .succeeds()
        .has_tokens(DEPOSITOR_SHARE, DEPOSIT - LOCKED_SHARES)
        .has_tokens(w.vault_asset, ASSET_OUT)
        .has_tokens(DEPOSITOR_USDC, 0)
        .has_tokens(router_treasury_pda(), DEPOSIT)
        .has_tokens(w.vault_usdc, 0);
}

/// A depositor's wallet plus their USDC, share, and asset token accounts (the
/// share account must exist before a deposit; the asset account before an
/// in-kind withdrawal).
fn add_depositor(test: &mut Test, w: &Pdas, owner: Pubkey, accounts: [Pubkey; 3], usdc: u64) {
    let [usdc_account, share_account, asset_account] = accounts;
    test.add(Wallet::new().at(owner));
    test.add(
        TokenAccount::new(USDC_MINT, owner)
            .at(usdc_account)
            .amount(usdc),
    );
    test.add(TokenAccount::new(w.share_mint, owner).at(share_account));
    test.add(TokenAccount::new(ASSET_MINT, owner).at(asset_account));
}

/// Deposit: declared accounts, then remaining accounts per basket asset
/// (asset_config, vault_asset, asset_mint, asset_rate, price_feed).
fn deposit_as(
    w: &Pdas,
    depositor: Pubkey,
    usdc_account: Pubkey,
    share_account: Pubkey,
    usdc_amount: u64,
    minimum_shares: u64,
) -> DepositInstruction {
    DepositInstruction {
        depositor,
        fund_index_seed: FUND_INDEX,
        usdc_mint: USDC_MINT,
        depositor_usdc_account: usdc_account,
        depositor_share_account: share_account,
        router_config: router_config_pda(),
        router_usdc_treasury: router_treasury_pda(),
        swap_router_program: router_id(),
        usdc_amount,
        minimum_shares,
        remaining_accounts: vec![
            AccountMeta::new_readonly(w.asset_config, false),
            AccountMeta::new(w.vault_asset, false),
            AccountMeta::new(ASSET_MINT, false),
            AccountMeta::new_readonly(router_rate_pda(&ASSET_MINT), false),
            AccountMeta::new_readonly(PRICE_FEED, false),
        ],
    }
}

/// Withdraw in kind: declared accounts, then remaining accounts per basket
/// asset (asset_config, vault_asset, asset_mint, user_asset_account).
fn withdraw(
    w: &Pdas,
    user: Pubkey,
    accounts: [Pubkey; 3],
    shares_to_burn: u64,
) -> WithdrawInstruction {
    let [usdc_account, share_account, asset_account] = accounts;
    WithdrawInstruction {
        user,
        fund_index_seed: FUND_INDEX,
        usdc_mint: USDC_MINT,
        user_share_account: share_account,
        user_usdc_account: usdc_account,
        shares_to_burn,
        min_usdc_out: 0,
        remaining_accounts: vec![
            AccountMeta::new_readonly(w.asset_config, false),
            AccountMeta::new(w.vault_asset, false),
            AccountMeta::new_readonly(ASSET_MINT, false),
            AccountMeta::new(asset_account, false),
        ],
    }
}

/// A holder's position valued in USDC minor units at the test's price: USDC
/// plus the asset at 250 USDC per token.
fn value_in_usdc(test: &Test, usdc_account: Pubkey, asset_account: Pubkey) -> u64 {
    test.tokens(usdc_account) + test.tokens(asset_account) * RATE / ONE_TOKEN
}

/// The first-depositor inflation attack: a small first deposit, then a donation
/// straight into the fund's USDC vault, then a 1,000 USDC deposit with no
/// `minimum_shares` floor. The program prices shares from the holdings it has
/// recorded, so the donation changes the vault's balance and nothing the
/// handler reads: the victim gets exactly the shares they would have got
/// without it, and the donated USDC stays in the vault outside the fund.
/// Modeled on the lending example's
/// `raw_token_donation_does_not_inflate_exchange_rate`.
#[test]
fn donation_does_not_inflate_share_price() {
    let test = &mut new_test();
    let w = setup_deposit(test);
    add_pyth_feed(test, PYTH_PRICE, NOW);

    // The attacker opens the fund with the shares the first deposit locks plus
    // the smallest amount that buys any of the asset at 250 USDC minor units
    // per asset minor unit: 1,250 minor units, which buy five of the asset's.
    const ATTACKER_DEPOSIT: u64 = LOCKED_SHARES + RATE / ONE_TOKEN;
    const ATTACKER_SHARES: u64 = ATTACKER_DEPOSIT - LOCKED_SHARES;
    const DONATION: u64 = 1_000_000_000; // 1,000 USDC
    const VICTIM_DEPOSIT: u64 = 1_000_000_000; // 1,000 USDC

    let attacker_accounts = [ATTACKER_USDC, ATTACKER_SHARE, ATTACKER_ASSET];
    let victim_accounts = [VICTIM_USDC, VICTIM_SHARE, VICTIM_ASSET];
    add_depositor(
        test,
        &w,
        ATTACKER,
        attacker_accounts,
        ATTACKER_DEPOSIT + DONATION,
    );
    add_depositor(test, &w, VICTIM, victim_accounts, VICTIM_DEPOSIT);

    // The empty-fund deposit is priced at one share per minor unit, of which
    // the attacker is minted all but the locked shares, and buys five minor
    // units of the asset.
    test.send(deposit_as(
        &w,
        ATTACKER,
        ATTACKER_USDC,
        ATTACKER_SHARE,
        ATTACKER_DEPOSIT,
        0,
    ))
    .succeeds()
    .has_tokens(ATTACKER_SHARE, ATTACKER_SHARES)
    .has_tokens(w.vault_asset, 5);
    let fund = test.read::<Fund>(&w.fund);
    assert_eq!(fund.total_shares, ATTACKER_DEPOSIT, "total_shares");

    // The attacker sends 1,000 USDC straight to the USDC vault with an ordinary
    // token transfer (SPL Token `Transfer`, instruction 3). The deposit handler
    // never ran, so the program records none of it.
    let mut transfer_data = vec![3u8];
    transfer_data.extend_from_slice(&DONATION.to_le_bytes());
    test.send(Instruction {
        program_id: SPL_TOKEN_PROGRAM_ID,
        accounts: vec![
            AccountMeta::new(ATTACKER_USDC, false),
            AccountMeta::new(w.vault_usdc, false),
            AccountMeta::new_readonly(ATTACKER, true),
        ],
        data: transfer_data,
    })
    .succeeds()
    .has_tokens(w.vault_usdc, DONATION);
    let fund = test.read::<Fund>(&w.fund);
    assert_eq!(fund.usdc_holdings, 0, "a donation is not recorded");

    // The victim deposits 1,000 USDC with no floor. Priced off the recorded NAV of
    // 1,250 minor units against 1,250 shares: 1,000,000,000 shares, the same as
    // with no donation at all. Read off the vault balance it would have been
    // 1,000,000,000 * 1,250 / 1,000,001,250 = 1,249.
    test.send(deposit_as(
        &w,
        VICTIM,
        VICTIM_USDC,
        VICTIM_SHARE,
        VICTIM_DEPOSIT,
        0,
    ))
    .succeeds()
    .has_tokens(VICTIM_SHARE, VICTIM_DEPOSIT);

    // The victim redeems everything in kind, all 1,000 USDC of it in the asset.
    test.send(withdraw(&w, VICTIM, victim_accounts, VICTIM_DEPOSIT))
        .succeeds()
        .has_tokens(VICTIM_SHARE, 0);
    assert_eq!(
        value_in_usdc(test, VICTIM_USDC, VICTIM_ASSET),
        VICTIM_DEPOSIT
    );

    // The attacker redeems their shares for their slice of what they deposited
    // through the handler: one minor unit of the asset, 250 USDC minor units.
    // The donation is never paid out and stays in the vault, and the locked
    // shares stay in the supply.
    test.send(withdraw(&w, ATTACKER, attacker_accounts, ATTACKER_SHARES))
        .succeeds()
        .has_tokens(ATTACKER_SHARE, 0)
        .has_tokens(w.vault_usdc, DONATION);
    assert_eq!(
        value_in_usdc(test, ATTACKER_USDC, ATTACKER_ASSET),
        ATTACKER_SHARES
    );

    let fund = test.read::<Fund>(&w.fund);
    assert_eq!(fund.total_shares, LOCKED_SHARES, "total_shares");
    assert_eq!(fund.usdc_holdings, 0, "usdc_holdings");
}

/// A deposit leg that spends USDC and buys none of its asset would mint shares
/// against no recorded value. At 250 USDC minor units per asset minor unit, a
/// one-minor-unit deposit is worth one share and buys nothing, so it must be
/// refused.
#[test]
fn deposit_rejects_leg_that_buys_nothing() {
    let test = &mut new_test();
    let w = setup_deposit(test);
    add_pyth_feed(test, PYTH_PRICE, NOW);

    // A deposit large enough to buy some of the asset goes through: 1 USDC
    // buys 4,000 minor units.
    send_deposit(test, &w)
        .succeeds()
        .has_tokens(w.vault_asset, DEPOSIT * ONE_TOKEN / RATE);
    let before = test.read::<Fund>(&w.fund);

    add_depositor(
        test,
        &w,
        ATTACKER,
        [ATTACKER_USDC, ATTACKER_SHARE, ATTACKER_ASSET],
        1,
    );

    test.send(deposit_as(
        &w,
        ATTACKER,
        ATTACKER_USDC,
        ATTACKER_SHARE,
        1,
        0,
    ))
    .fails_with(FundError::DepositTooSmall);

    let fund = test.read::<Fund>(&w.fund);
    assert_eq!(fund.total_shares, before.total_shares, "total_shares");
    assert_eq!(
        read_asset_holdings(&fund.asset_holdings)[0],
        read_asset_holdings(&before.asset_holdings)[0],
        "asset_holdings"
    );
}

// The two-asset standard fund the rebalance tests share, the same basket as the
// Anchor suite: TSLAx at index 0 (40%) and NVDAx at index 1 (60%), both bought
// and sold through the router.
const TSLA_MINT: Pubkey = Pubkey::new_from_array([20; 32]);
const NVDA_MINT: Pubkey = Pubkey::new_from_array([21; 32]);
const TSLA_FEED: Pubkey = Pubkey::new_from_array([22; 32]);
/// A second account holding TSLAx's feed data, for a wrong-feed test that
/// cannot pass `TSLA_FEED` twice.
const TSLA_FEED_COPY: Pubkey = Pubkey::new_from_array([26; 32]);
const NVDA_FEED: Pubkey = Pubkey::new_from_array([23; 32]);
const THIRD_MINT: Pubkey = Pubkey::new_from_array([24; 32]);
const THIRD_FEED: Pubkey = Pubkey::new_from_array([25; 32]);

const TSLA_PRICE: i64 = 25_000_000_000; // $250
const NVDA_PRICE: i64 = 18_000_000_000; // $180
const TSLA_RATE: u64 = 250_000_000; // router USDC minor units per whole token
const NVDA_RATE: u64 = 180_000_000;

fn registry_pda(test: &Test) -> Pubkey {
    test.derive_pda(Registry::seeds(&AUTHORITY))
}

fn fund_pda(test: &Test) -> Pubkey {
    test.derive_pda(Fund::seeds(&FUND_INDEX))
}

fn asset_config_pda(test: &Test, index: u8) -> Pubkey {
    test.derive_pda(AssetConfig::seeds(&fund_pda(test), &index))
}

fn asset_vault_pda(test: &Test, index: u8) -> Pubkey {
    test.derive_pda(AssetVaultPda::seeds(&fund_pda(test), &index))
}

fn usdc_vault_pda(test: &Test) -> Pubkey {
    test.derive_pda(UsdcVaultPda::seeds(&fund_pda(test)))
}

fn share_mint_pda(test: &Test) -> Pubkey {
    test.derive_pda(ShareMintPda::seeds(&fund_pda(test)))
}

fn approve_asset(test: &mut Test, mint: Pubkey, feed: Pubkey) {
    test.send(ApproveAssetInstruction {
        authority: AUTHORITY,
        asset_mint: mint,
        price_feed: feed,
    })
    .succeeds();
}

/// Mints, router (config + rates + treasury), Pyth feeds, and a registry with
/// TSLAx and NVDAx approved. Does not create the fund.
fn setup_full(test: &mut Test) {
    setup_with_tsla_decimals(test, ASSET_DECIMALS);
}

/// `setup_full`, with TSLAx minted at `tsla_decimals` instead of eight.
fn setup_with_tsla_decimals(test: &mut Test, tsla_decimals: u8) {
    load_router(test);
    test.add(Wallet::new().at(AUTHORITY));
    test.add(Wallet::new().at(MANAGER));
    test.add(Mint::new(AUTHORITY).at(USDC_MINT).decimals(USDC_DECIMALS));
    // The router config account is every asset's mint authority, so the router
    // can mint it on swap.
    test.add(
        Mint::new(router_config_pda())
            .at(TSLA_MINT)
            .decimals(tsla_decimals),
    );
    test.add(
        Mint::new(router_config_pda())
            .at(NVDA_MINT)
            .decimals(ASSET_DECIMALS),
    );
    write_price_feed(test, TSLA_FEED, TSLA_PRICE, -8, NOW, 1);
    write_price_feed(test, NVDA_FEED, NVDA_PRICE, -8, NOW, 1);

    initialize_router(test);
    set_router_rate(test, TSLA_MINT, TSLA_RATE);
    set_router_rate(test, NVDA_MINT, NVDA_RATE);

    test.send(InitializeRegistryInstruction {
        authority: AUTHORITY,
    })
    .succeeds();
    approve_asset(test, TSLA_MINT, TSLA_FEED);
    approve_asset(test, NVDA_MINT, NVDA_FEED);
}

fn initialize_fund_instruction(
    test: &Test,
    rebalance_threshold_bps: u16,
) -> InitializeFundInstruction {
    InitializeFundInstruction {
        manager: MANAGER,
        usdc_mint: USDC_MINT,
        registry: registry_pda(test),
        index: FUND_INDEX,
        fee_bps: FEE_BPS,
        max_slippage_bps: MAX_SLIPPAGE_BPS,
        rebalance_threshold_bps,
        swap_router: router_id(),
    }
}

fn init_fund(test: &mut Test) {
    let ix = initialize_fund_instruction(test, REBALANCE_THRESHOLD_BPS);
    test.send(ix).succeeds();
}

fn add_asset(test: &mut Test, index: u8, mint: Pubkey, weight_bps: u16) {
    let registry = registry_pda(test);
    test.send(AddAssetInstruction {
        manager: MANAGER,
        fund_index_seed: FUND_INDEX,
        registry,
        asset_mint: mint,
        fund_asset_count_seed: index,
        weight_bps,
    })
    .succeeds();
}

/// init fund + add TSLAx (index 0, 40%) + NVDAx (index 1, 60%).
fn standard_fund(test: &mut Test) {
    init_fund(test);
    add_asset(test, 0, TSLA_MINT, 4000);
    add_asset(test, 1, NVDA_MINT, 6000);
}

/// One asset's deposit remaining_accounts, in the order the handler reads:
/// [asset_config, vault, mint, rate, price_feed]. Deposit deploys into the asset,
/// so vault and mint must be writable.
fn asset_deposit_metas(test: &Test, index: u8, mint: Pubkey, feed: Pubkey) -> Vec<AccountMeta> {
    vec![
        AccountMeta::new_readonly(asset_config_pda(test, index), false),
        AccountMeta::new(asset_vault_pda(test, index), false),
        AccountMeta::new(mint, false),
        AccountMeta::new_readonly(router_rate_pda(&mint), false),
        AccountMeta::new_readonly(feed, false),
    ]
}

/// remaining_accounts for a deposit into the two-asset standard fund.
fn deposit_remaining(test: &Test) -> Vec<AccountMeta> {
    let mut metas = asset_deposit_metas(test, 0, TSLA_MINT, TSLA_FEED);
    metas.extend(asset_deposit_metas(test, 1, NVDA_MINT, NVDA_FEED));
    metas
}

/// A depositor's wallet and token accounts in the standard fund's mints.
struct User {
    owner: Pubkey,
    usdc: Pubkey,
    share: Pubkey,
    tsla: Pubkey,
    nvda: Pubkey,
}

fn fund_user(test: &mut Test, usdc_amount: u64) -> User {
    let owner = test.add(Wallet::new());
    User {
        owner,
        usdc: test.add(TokenAccount::new(USDC_MINT, owner).amount(usdc_amount)),
        share: test.add(TokenAccount::new(share_mint_pda(test), owner)),
        tsla: test.add(TokenAccount::new(TSLA_MINT, owner)),
        nvda: test.add(TokenAccount::new(NVDA_MINT, owner)),
    }
}

fn deposit_instruction(
    user: &User,
    usdc_amount: u64,
    remaining_accounts: Vec<AccountMeta>,
) -> DepositInstruction {
    DepositInstruction {
        depositor: user.owner,
        fund_index_seed: FUND_INDEX,
        usdc_mint: USDC_MINT,
        depositor_usdc_account: user.usdc,
        depositor_share_account: user.share,
        router_config: router_config_pda(),
        router_usdc_treasury: router_treasury_pda(),
        swap_router_program: router_id(),
        usdc_amount,
        minimum_shares: 1,
        remaining_accounts,
    }
}

fn do_deposit(test: &mut Test, user: &User, usdc_amount: u64) {
    let ix = deposit_instruction(user, usdc_amount, deposit_remaining(test));
    test.send(ix).succeeds();
}

/// Burn `shares` of the standard fund and take the payout in kind.
fn do_withdraw(test: &mut Test, user: &User, shares: u64) {
    let ix = withdraw_to(test, user, shares, user.tsla, user.nvda);
    test.send(ix).succeeds();
}

/// A withdrawal of `shares` of the standard fund by `user`, paying TSLAx to
/// `tsla_recipient` and NVDAx to `nvda_recipient`.
fn withdraw_to(
    test: &Test,
    user: &User,
    shares: u64,
    tsla_recipient: Pubkey,
    nvda_recipient: Pubkey,
) -> WithdrawInstruction {
    let mut remaining_accounts = Vec::new();
    for (index, mint, recipient) in [
        (0, TSLA_MINT, tsla_recipient),
        (1, NVDA_MINT, nvda_recipient),
    ] {
        remaining_accounts.extend([
            AccountMeta::new_readonly(asset_config_pda(test, index), false),
            AccountMeta::new(asset_vault_pda(test, index), false),
            AccountMeta::new_readonly(mint, false),
            AccountMeta::new(recipient, false),
        ]);
    }
    WithdrawInstruction {
        user: user.owner,
        fund_index_seed: FUND_INDEX,
        usdc_mint: USDC_MINT,
        user_share_account: user.share,
        user_usdc_account: user.usdc,
        shares_to_burn: shares,
        min_usdc_out: 0,
        remaining_accounts,
    }
}

/// Move NVDAx's price: rewrite its Pyth feed and update the router rate to match.
fn set_nvda_price(test: &mut Test, price: i64, rate: u64) {
    write_price_feed(test, NVDA_FEED, price, -8, NOW, 1);
    set_router_rate(test, NVDA_MINT, rate);
}

fn set_weight(test: &mut Test, index: u8, weight_bps: u16) {
    test.send(SetWeightInstruction {
        manager: MANAGER,
        fund_index_seed: FUND_INDEX,
        asset_config_index_seed: index,
        weight_bps,
    })
    .succeeds();
}

/// The fund's recorded USDC and per-asset holdings.
fn read_holdings(test: &Test) -> (u64, [u64; MAX_ASSETS as usize]) {
    let fund = test.read::<Fund>(&fund_pda(test));
    (
        fund.usdc_holdings,
        read_asset_holdings(&fund.asset_holdings),
    )
}

/// Recorded holdings must equal the vaults' token balances whenever nothing has
/// been donated: a mismatch means a handler moved tokens without recording it.
fn assert_holdings_match_vaults(test: &Test) {
    let (usdc_holdings, asset_holdings) = read_holdings(test);
    assert_eq!(
        usdc_holdings,
        test.tokens(usdc_vault_pda(test)),
        "recorded USDC matches the USDC vault"
    );
    assert_eq!(
        asset_holdings[0],
        test.tokens(asset_vault_pda(test, 0)),
        "recorded TSLAx matches the TSLAx vault"
    );
    assert_eq!(
        asset_holdings[1],
        test.tokens(asset_vault_pda(test, 1)),
        "recorded NVDAx matches the NVDAx vault"
    );
}

/// A rebalance of the fund, signed by `caller`: the program computes the trade,
/// so the caller names only the pair. The remaining accounts are the same five
/// per asset that a deposit takes.
fn rebalance_instruction_with(
    caller: Pubkey,
    sell_index: u8,
    buy_index: u8,
    remaining_accounts: Vec<AccountMeta>,
) -> RebalanceInstruction {
    RebalanceInstruction {
        caller,
        fund_index_seed: FUND_INDEX,
        usdc_mint: USDC_MINT,
        router_config: router_config_pda(),
        router_usdc_treasury: router_treasury_pda(),
        swap_router_program: router_id(),
        sell_index,
        buy_index,
        remaining_accounts,
    }
}

/// Rebalance the standard fund, signed by a fresh wallet that is neither the
/// manager nor a depositor.
fn try_rebalance(test: &mut Test, sell_index: u8, buy_index: u8) -> Outcome<'_> {
    let stranger = test.add(Wallet::new());
    let ix = rebalance_instruction_with(stranger, sell_index, buy_index, deposit_remaining(test));
    test.send(ix)
}

fn do_rebalance(test: &mut Test, sell_index: u8, buy_index: u8) {
    try_rebalance(test, sell_index, buy_index).succeeds();
}

/// Transfer `amount` from a token account straight into a fund vault with an
/// ordinary token transfer (SPL Token `Transfer`, instruction 3), never calling
/// a handler.
fn donate_token(test: &mut Test, owner: Pubkey, from: Pubkey, vault: Pubkey, amount: u64) {
    let mut transfer_data = vec![3u8];
    transfer_data.extend_from_slice(&amount.to_le_bytes());
    test.send(Instruction {
        program_id: SPL_TOKEN_PROGRAM_ID,
        accounts: vec![
            AccountMeta::new(from, false),
            AccountMeta::new(vault, false),
            AccountMeta::new_readonly(owner, true),
        ],
        data: transfer_data,
    })
    .succeeds();
}

/// Deposit values each asset rounding up, so the NAV it prices shares against
/// is never understated. A 1 USDC first deposit leaves the fund holding 160,000
/// TSLAx minor units, worth exactly 400,000 USDC minor units, and 333,333
/// NVDAx minor units, worth 599,999.4. A second 1 USDC deposit buys the same
/// amounts, and the value it adds is floored per asset: 400,000 + 599,999 =
/// 999,999. Floored per asset the NAV would also be 999,999 and the deposit
/// would mint floor(999,999 * 1,000,000 / 999,999) = 1,000,000 shares, a full
/// share for 0.4 of a minor unit it did not add, taken from the first holder.
/// Rounded up the NAV is 1,000,000 and the deposit mints
/// floor(999,999 * 1,000,000 / 1,000,000) = 999,999.
#[test]
fn test_deposit_values_assets_rounding_up() {
    let test = &mut new_test();
    setup_full(test);
    standard_fund(test);

    let amount = 1_000_000u64; // 1 USDC
    let first = fund_user(test, amount);
    do_deposit(test, &first, amount);
    let (usdc_holdings, asset_holdings) = read_holdings(test);
    assert_eq!(usdc_holdings, 0);
    assert_eq!(asset_holdings[0], 160_000);
    assert_eq!(asset_holdings[1], 333_333);
    assert_eq!(test.tokens(first.share), 1_000_000 - LOCKED_SHARES);

    let second = fund_user(test, amount);
    do_deposit(test, &second, amount);
    assert_eq!(
        test.tokens(second.share),
        999_999,
        "a NAV floored per asset would have minted 1,000,000 shares"
    );
    let fund = test.read::<Fund>(&fund_pda(test));
    assert_eq!(fund.total_shares, 1_999_999);
}

#[test]
fn test_rebalance() {
    let test = &mut new_test();
    setup_full(test);
    standard_fund(test);

    // Alice deposits 900 USDC, auto-deployed to 1.44 TSLAx + 3.0 NVDAx (exactly 40/60).
    let alice = fund_user(test, 900_000_000);
    do_deposit(test, &alice, 900_000_000);

    // NVDAx rises 180 -> 200, pushing the basket to 37.5 / 62.5 by value.
    set_nvda_price(test, 20_000_000_000, 200_000_000);

    // A stranger, neither the manager nor a depositor, rebalances. The program
    // computes the trade back to 40/60: NVDAx is $24 over its $576 target and
    // TSLAx $24 under its $384 target, so it sells 0.12 NVDAx for 24 USDC and
    // buys 0.096 TSLAx with it.
    do_rebalance(test, 1, 0);

    // 1.44 + 0.096 = 1.536 TSLAx; 3.0 - 0.12 = 2.88 NVDAx. Now 384 / 576 = 40 / 60.
    // The USDC vault nets to zero across the two legs.
    assert_eq!(test.tokens(asset_vault_pda(test, 0)), 153_600_000);
    assert_eq!(test.tokens(asset_vault_pda(test, 1)), 288_000_000);
    assert_eq!(test.tokens(usdc_vault_pda(test)), 0);
    assert_holdings_match_vaults(test);
}

/// Rebalance's sell floor rounds up, in the fund's favour. With NVDAx at
/// $200.00000001 the trade sells 11,999,999 NVDAx minor units, worth
/// 23,999,998.0012 USDC minor units, and the 1% tolerance keeps
/// 23,759,998.001188 of that, so the floor is 23,759,999. A router quoting
/// exactly 1% under $200 pays 23,759,998: a floor taken from the value floored
/// to 23,999,998 would be 23,759,998 and accept that sale, a fraction of a
/// minor unit short of the tolerance. Here it is refused, and a quote that pays
/// 23,759,999 goes through.
#[test]
fn test_rebalance_sell_floor_rounds_up() {
    let test = &mut new_test();
    setup_full(test);
    standard_fund(test);
    let alice = fund_user(test, 900_000_000);
    do_deposit(test, &alice, 900_000_000);

    set_nvda_price(test, 20_000_000_001, 198_000_000);
    try_rebalance(test, 1, 0).fails(ProgramError::Custom(ROUTER_SLIPPAGE_EXCEEDED));

    // 11,999,999 * 198,000,009 / 10^8 = 23,759,999.08, floored by the router.
    set_nvda_price(test, 20_000_000_001, 198_000_009);
    do_rebalance(test, 1, 0);

    // 23,759,999 USDC buys 9,503,999 TSLAx minor units at $250.
    assert_eq!(
        test.tokens(asset_vault_pda(test, 1)),
        300_000_000 - 11_999_999
    );
    assert_eq!(
        test.tokens(asset_vault_pda(test, 0)),
        144_000_000 + 9_503_999
    );
    assert_eq!(test.tokens(usdc_vault_pda(test)), 0);
    assert_holdings_match_vaults(test);
}

/// A fund sitting at its target weights has nothing to rebalance, in either
/// direction, so nobody can trade it.
#[test]
fn test_rebalance_refuses_fund_at_target() {
    let test = &mut new_test();
    setup_full(test);
    standard_fund(test);
    let alice = fund_user(test, 900_000_000);
    do_deposit(test, &alice, 900_000_000);

    // A fund at target must not sell NVDAx, nor TSLAx.
    try_rebalance(test, 1, 0).fails_with(FundError::DriftBelowThreshold);
    try_rebalance(test, 0, 1).fails_with(FundError::DriftBelowThreshold);
}

/// Drift smaller than the fund's threshold is not worth the slippage of a
/// trade, so the rebalance is refused.
#[test]
fn test_rebalance_refuses_drift_below_threshold() {
    let test = &mut new_test();
    setup_full(test);
    standard_fund(test);
    let alice = fund_user(test, 900_000_000);
    do_deposit(test, &alice, 900_000_000);

    // NVDAx 180 -> 185: 555 of a 915 fund is 60.66%, 0.66 points over its 60%
    // target and under the two-point threshold.
    set_nvda_price(test, 18_500_000_000, 185_000_000);
    try_rebalance(test, 1, 0).fails_with(FundError::DriftBelowThreshold);
    assert_eq!(read_holdings(test).1[1], 300_000_000);
}

/// Churn: once a rebalance has restored the weights, calling it again, in
/// either direction, finds nothing to do. Nobody can trade the fund back and
/// forth to bleed it through slippage.
#[test]
fn test_rebalance_cannot_churn() {
    let test = &mut new_test();
    setup_full(test);
    standard_fund(test);
    let alice = fund_user(test, 900_000_000);
    do_deposit(test, &alice, 900_000_000);

    set_nvda_price(test, 20_000_000_000, 200_000_000);
    do_rebalance(test, 1, 0);
    let after_first = read_holdings(test);

    // A second rebalance must find nothing to sell, and rebalancing back the
    // other way must be refused.
    try_rebalance(test, 1, 0).fails_with(FundError::DriftBelowThreshold);
    try_rebalance(test, 0, 1).fails_with(FundError::DriftBelowThreshold);
    assert_eq!(read_holdings(test), after_first);
}

/// A third basket asset the router can trade: its own mint (the router holds
/// the mint authority), router rate, Pyth feed, and registry approval.
fn create_routable_asset(test: &mut Test, price: i64, rate: u64) {
    test.add(
        Mint::new(router_config_pda())
            .at(THIRD_MINT)
            .decimals(ASSET_DECIMALS),
    );
    set_router_rate(test, THIRD_MINT, rate);
    write_price_feed(test, THIRD_FEED, price, -8, NOW, 1);
    approve_asset(test, THIRD_MINT, THIRD_FEED);
}

/// The buy side must be under its target: a rebalance cannot pour the sale into
/// an asset already at or over its weight. Two assets cannot show this, since
/// when one is over its target the other is under by the same amount, so the
/// fund here holds a third, at 40/40/20.
#[test]
fn test_rebalance_refuses_buying_overweight_asset() {
    let test = &mut new_test();
    setup_full(test);
    init_fund(test);
    create_routable_asset(test, 10_000_000_000, 100_000_000); // $100
    add_asset(test, 0, TSLA_MINT, 4000);
    add_asset(test, 1, NVDA_MINT, 4000);
    add_asset(test, 2, THIRD_MINT, 2000);

    let mut remaining = deposit_remaining(test);
    remaining.extend(asset_deposit_metas(test, 2, THIRD_MINT, THIRD_FEED));
    let alice = fund_user(test, 1_000_000_000);
    let ix = deposit_instruction(&alice, 1_000_000_000, remaining.clone());
    test.send(ix).succeeds();

    // NVDAx and the third asset both rise 30%. NVDAx is about $520 of $1,180
    // against a $472 target; the third asset $260 against $236; TSLAx $400
    // against $472. NVDAx is over by more than the threshold, the third asset
    // is over too, and only TSLAx is under.
    set_nvda_price(test, 23_400_000_000, 234_000_000);
    write_price_feed(test, THIRD_FEED, 13_000_000_000, -8, NOW, 1);
    set_router_rate(test, THIRD_MINT, 130_000_000);

    // An over-weight asset must not be bought.
    let stranger = test.add(Wallet::new());
    test.send(rebalance_instruction_with(
        stranger,
        1,
        2,
        remaining.clone(),
    ))
    .fails_with(FundError::NotUnderweight);

    // Naming the same asset on both sides is refused outright.
    test.send(rebalance_instruction_with(
        stranger,
        1,
        1,
        remaining.clone(),
    ))
    .fails_with(FundError::SameMint);

    // Selling NVDAx into TSLAx, the asset that is under, goes through.
    test.send(rebalance_instruction_with(stranger, 1, 0, remaining))
        .succeeds();
    assert!(read_holdings(test).1[0] > 160_000_000);
}

/// A rebalance values every asset, so it needs every asset's accounts, as a
/// deposit does.
#[test]
fn test_rebalance_rejects_incomplete_assets() {
    let test = &mut new_test();
    setup_full(test);
    standard_fund(test);
    let alice = fund_user(test, 900_000_000);
    do_deposit(test, &alice, 900_000_000);
    set_nvda_price(test, 20_000_000_000, 200_000_000);

    // A rebalance missing an asset must revert.
    let stranger = test.add(Wallet::new());
    let mut remaining = deposit_remaining(test);
    remaining.truncate(remaining.len() - 5);
    test.send(rebalance_instruction_with(stranger, 1, 0, remaining))
        .fails_with(FundError::IncompleteAssetAccounts);
}

/// Setting a weight to zero retires an asset, and a rebalance then sells all of
/// it, however little is left: a retired asset needs no threshold, because
/// selling it to zero is a trade that can happen only once.
#[test]
fn test_rebalance_sells_retired_asset() {
    let test = &mut new_test();
    setup_full(test);
    standard_fund(test);
    let alice = fund_user(test, 900_000_000);
    do_deposit(test, &alice, 900_000_000);

    // Maria retires NVDAx and moves its weight to TSLAx.
    set_weight(test, 1, 0);
    set_weight(test, 0, 10_000);

    // NVDAx falls to $1, so the 3 NVDAx left are $3 of a $363 fund: under one
    // percentage point, below the two-point threshold.
    set_nvda_price(test, 100_000_000, 1_000_000);
    do_rebalance(test, 1, 0);

    // All 3 NVDAx sold for 3 USDC, which bought 0.012 TSLAx.
    let (usdc_holdings, asset_holdings) = read_holdings(test);
    assert_eq!(asset_holdings[1], 0);
    assert_eq!(asset_holdings[0], 145_200_000);
    assert_eq!(usdc_holdings, 0);
    assert_holdings_match_vaults(test);

    // A retired asset already sold has nothing left to sell.
    try_rebalance(test, 1, 0).fails_with(FundError::DriftBelowThreshold);
}

/// Donations can neither force a rebalance nor pay for one. Donated NVDAx is not
/// recorded, so it cannot push NVDAx over its target; donated USDC is never
/// spent, because the buy leg invests only what the sale brought in.
#[test]
fn test_rebalance_ignores_donations() {
    let test = &mut new_test();
    setup_full(test);
    standard_fund(test);
    let alice = fund_user(test, 900_000_000);
    do_deposit(test, &alice, 900_000_000);

    // The donor gets NVDAx the way anyone can: deposit, then withdraw in kind.
    let donor = fund_user(test, 200_000_000);
    do_deposit(test, &donor, 100_000_000);
    let donor_shares = test.tokens(donor.share);
    do_withdraw(test, &donor, donor_shares);
    let donated_nvda = test.tokens(donor.nvda);
    assert!(donated_nvda > 0);
    let (vault_nvda, vault_usdc) = (asset_vault_pda(test, 1), usdc_vault_pda(test));
    donate_token(test, donor.owner, donor.nvda, vault_nvda, donated_nvda);
    donate_token(test, donor.owner, donor.usdc, vault_usdc, 100_000_000);

    // Counted, the donated NVDAx would put NVDAx far over its target. Recorded
    // holdings are still 40/60, so there is nothing to rebalance.
    try_rebalance(test, 1, 0).fails_with(FundError::DriftBelowThreshold);

    // A real price move does drift the fund, and the rebalance spends only
    // what its sale brought in: the donated USDC is still in the vault, outside
    // the recorded holdings.
    set_nvda_price(test, 20_000_000_000, 200_000_000);
    do_rebalance(test, 1, 0);
    let (usdc_holdings, asset_holdings) = read_holdings(test);
    assert_eq!(usdc_holdings, 0);
    assert_eq!(test.tokens(vault_usdc), 100_000_000);
    assert_eq!(asset_holdings[1] + donated_nvda, test.tokens(vault_nvda));
}

/// The threshold is fixed at creation, within bounds: a manager cannot set it
/// near zero, where the fund would trade on every small move, or so high that
/// the target weights stop describing the fund.
#[test]
fn test_initialize_rejects_threshold_out_of_range() {
    let test = &mut new_test();
    setup_full(test);
    for threshold in [
        0,
        MIN_REBALANCE_THRESHOLD_BPS - 1,
        MAX_REBALANCE_THRESHOLD_BPS + 1,
    ] {
        // A threshold outside the bounds must be rejected.
        let ix = initialize_fund_instruction(test, threshold);
        test.send(ix)
            .fails_with(FundError::RebalanceThresholdOutOfRange);
    }
    init_fund(test);
    let fund = test.read::<Fund>(&fund_pda(test));
    assert_eq!(fund.rebalance_threshold_bps, REBALANCE_THRESHOLD_BPS);
}

/// Valuation scales by each asset's decimals and each feed's exponent. TSLAx
/// here keeps its eight decimals but is priced by a Pyth equity feed with
/// exponent -5, so it differs from the story in exponent only, while NVDAx
/// keeps its -8 feed and USDC its six decimals. Assuming -8 would value
/// Alice's 1.44 TSLAx at $360 * 1,000, and Bob's deposit would buy almost no
/// shares. Scaled correctly, every figure matches the story.
#[test]
fn test_valuation_scales_by_decimals_and_exponent() {
    let test = &mut new_test();
    run_story_with_tsla_decimals(test, ASSET_DECIMALS);
}

/// The same story with TSLAx at nine decimals on the exponent -5 feed, so the
/// decimals vary as well as the exponent: assuming eight decimals and -8 would
/// value Alice's 1.44 TSLAx at $360 * 10 * 1,000. The share counts are the
/// story's; only the TSLAx holdings carry the extra digit.
#[test]
fn test_valuation_scales_by_nine_decimals_and_exponent() {
    let test = &mut new_test();
    run_story_with_tsla_decimals(test, 9);
}

/// Runs the story's deposit, rebalance and second deposit with TSLAx minted at
/// `tsla_decimals` and priced by an exponent -5 feed, asserting the story's
/// share counts and the holdings in each asset's minor units.
fn run_story_with_tsla_decimals(test: &mut Test, tsla_decimals: u8) {
    setup_with_tsla_decimals(test, tsla_decimals);
    write_price_feed(test, TSLA_FEED, 25_000_000, -5, NOW, 1); // $250
    standard_fund(test);
    assert_eq!(
        test.read::<AssetConfig>(&asset_config_pda(test, 0))
            .decimals,
        tsla_decimals
    );
    assert_eq!(
        test.read::<AssetConfig>(&asset_config_pda(test, 1))
            .decimals,
        ASSET_DECIMALS
    );
    // One whole TSLAx in minor units; 1.44 TSLAx is 144_000_000 at eight
    // decimals and 1_440_000_000 at nine.
    let tsla_unit = 10u64.pow(u32::from(tsla_decimals));

    // Alice's 900 USDC deploys to 1.44 TSLAx and 3 NVDAx.
    let alice = fund_user(test, 900_000_000);
    do_deposit(test, &alice, 900_000_000);
    assert_eq!(test.tokens(alice.share), 900_000_000 - LOCKED_SHARES);
    assert_eq!(read_holdings(test).1[0], 144 * tsla_unit / 100);
    assert_eq!(read_holdings(test).1[1], 300_000_000);

    // NVDAx to $200. The rebalance computes its trade in the same units: 0.12
    // NVDAx sold for 24 USDC, which buys 0.096 TSLAx, back to 40/60.
    set_nvda_price(test, 20_000_000_000, 200_000_000);
    do_rebalance(test, 1, 0);
    assert_eq!(read_holdings(test).1[0], 1_536 * tsla_unit / 1_000);
    assert_eq!(read_holdings(test).1[1], 288_000_000);

    // The fund is worth $960, so Bob's 480 USDC buys 450 shares.
    let bob = fund_user(test, 480_000_000);
    do_deposit(test, &bob, 480_000_000);
    assert_eq!(test.tokens(bob.share), 450_000_000);
    assert_eq!(read_holdings(test).1[0], 2_304 * tsla_unit / 1_000);
    assert_eq!(read_holdings(test).1[1], 432_000_000);
    assert_holdings_match_vaults(test);
}

/// A price the oracle is unsure of is not traded on. With NVDAx's confidence
/// interval at 2% of its price, past the 1% limit, deposit and rebalance both
/// refuse, but withdraw still pays out in kind: it reads no price, so investors
/// can always leave. A band of exactly 1% is accepted.
#[test]
fn test_wide_confidence_price_rejected() {
    let test = &mut new_test();
    setup_full(test);
    standard_fund(test);

    // Alice deposits 900 USDC: 1.44 TSLAx + 3.0 NVDAx at 40/60.
    let alice = fund_user(test, 900_000_000);
    do_deposit(test, &alice, 900_000_000);

    // NVDAx rises to $200, so the fund has drifted and needs a rebalance. Then
    // its feed reports a $4 confidence interval: 2% of the price.
    set_nvda_price(test, 20_000_000_000, 200_000_000);
    write_price_feed_with_confidence(test, NVDA_FEED, 20_000_000_000, 400_000_000, -8, NOW, 1);

    let bob = fund_user(test, 480_000_000);
    let ix = deposit_instruction(&bob, 480_000_000, deposit_remaining(test));
    test.send(ix).fails_with(FundError::OracleConfidenceTooWide);
    try_rebalance(test, 1, 0).fails_with(FundError::OracleConfidenceTooWide);

    // Withdraw reads no price: Alice takes half her shares out in kind.
    do_withdraw(test, &alice, 450_000_000);
    assert_eq!(test.tokens(alice.tsla), 72_000_000);
    assert_eq!(test.tokens(alice.nvda), 150_000_000);

    // A $2 interval is exactly 1% of the price, which is accepted: the
    // rebalance sells 0.06 NVDAx for 12 USDC and buys 0.048 TSLAx.
    write_price_feed_with_confidence(test, NVDA_FEED, 20_000_000_000, 200_000_000, -8, NOW, 1);
    do_rebalance(test, 1, 0);
    let (_, holdings) = read_holdings(test);
    assert_eq!(holdings[0], 76_800_000);
    assert_eq!(holdings[1], 144_000_000);
    assert_holdings_match_vaults(test);
}

/// The manager's share token account, and the fee collection that mints to
/// it. Anyone may send it; the authority pays here.
fn collect_fees(test: &mut Test) -> (Pubkey, CollectFeesInstruction) {
    let manager_share = test.add(TokenAccount::new(share_mint_pda(test), MANAGER));
    let instruction = CollectFeesInstruction {
        manager: MANAGER,
        fund_index_seed: FUND_INDEX,
        manager_share_account: manager_share,
        payer: AUTHORITY,
    };
    (manager_share, instruction)
}

/// A year's fee on a 1,000 USDC fund: 1% of 1,000,000,000 shares is
/// 10,000,000 shares, exactly, minted to the manager on top of the supply.
#[test]
fn test_collect_fees() {
    let test = &mut new_test();
    setup_full(test);
    standard_fund(test);
    let user = fund_user(test, 1_000_000_000);
    do_deposit(test, &user, 1_000_000_000);

    test.warp_to_timestamp(NOW + SECONDS_PER_YEAR);
    let (manager_share, instruction) = collect_fees(test);
    test.send(instruction)
        .succeeds()
        .has_tokens(manager_share, 10_000_000);
    let fund = test.read::<Fund>(&fund_pda(test));
    assert_eq!(fund.total_shares, 1_010_000_000);
}

/// A fee that is not a whole number of shares rounds up, against the holders:
/// one day of a 1% fee on 1,000,000,000 shares is 27,397.26 shares, and the
/// manager is minted 27,398.
#[test]
fn test_collect_fees_rounds_up() {
    let test = &mut new_test();
    setup_full(test);
    standard_fund(test);
    let user = fund_user(test, 1_000_000_000);
    do_deposit(test, &user, 1_000_000_000);

    test.warp_to_timestamp(NOW + SECONDS_PER_DAY);
    let (manager_share, instruction) = collect_fees(test);
    test.send(instruction)
        .succeeds()
        .has_tokens(manager_share, 27_398);
    let fund = test.read::<Fund>(&fund_pda(test));
    assert_eq!(fund.total_shares, 1_000_027_398);
}

/// The balances a refused transaction must leave as they were: the fund's
/// three vaults, the router's USDC treasury and `token_accounts`, then the
/// fund's recorded share supply.
fn balances(test: &Test, token_accounts: &[Pubkey]) -> Vec<u64> {
    let mut accounts = vec![
        usdc_vault_pda(test),
        asset_vault_pda(test, 0),
        asset_vault_pda(test, 1),
        router_treasury_pda(),
    ];
    accounts.extend_from_slice(token_accounts);
    let mut balances: Vec<u64> = accounts
        .iter()
        .map(|account| test.tokens(*account))
        .collect();
    balances.push(test.read::<Fund>(&fund_pda(test)).total_shares);
    balances
}

/// Each asset is priced from the Pyth account the registry bound to it. A
/// fresh, fully verified feed for another asset is refused with
/// `InvalidPriceFeed`: with TSLAx's $250 feed in NVDAx's place, a deposit and
/// a rebalance both fail and no tokens or shares move. With NVDAx's own feed
/// the same rebalance makes `test_rebalance`'s trade.
#[test]
fn test_wrong_price_feed_rejected() {
    let test = &mut new_test();
    setup_full(test);
    standard_fund(test);

    // Alice deposits 900 USDC: 1.44 TSLAx + 3.0 NVDAx at 40/60. NVDAx then
    // rises to $200, so the fund has drifted and needs a rebalance.
    let alice = fund_user(test, 900_000_000);
    do_deposit(test, &alice, 900_000_000);
    set_nvda_price(test, 20_000_000_000, 200_000_000);

    // NVDAx's price feed is the fifth of its five accounts, the tenth overall.
    // Quasar 0.2.0 refuses an account passed twice, and TSLA_FEED is already
    // the fifth account, so the wrong feed is a copy of TSLAx's feed at its
    // own address: fresh, fully verified, and not the feed bound to NVDAx.
    write_price_feed(test, TSLA_FEED_COPY, TSLA_PRICE, -8, NOW, 1);
    let mut remaining = deposit_remaining(test);
    remaining[9] = AccountMeta::new_readonly(TSLA_FEED_COPY, false);

    let bob = fund_user(test, 480_000_000);
    let before = balances(test, &[bob.usdc, bob.share]);
    let ix = deposit_instruction(&bob, 480_000_000, remaining.clone());
    test.send(ix).fails_with(FundError::InvalidPriceFeed);
    let stranger = test.add(Wallet::new());
    let ix = rebalance_instruction_with(stranger, 1, 0, remaining);
    test.send(ix).fails_with(FundError::InvalidPriceFeed);
    assert_eq!(
        balances(test, &[bob.usdc, bob.share]),
        before,
        "no tokens or shares moved"
    );

    // With NVDAx's own feed the rebalance sells 0.12 NVDAx and buys 0.096 TSLAx.
    do_rebalance(test, 1, 0);
    let (_, holdings) = read_holdings(test);
    assert_eq!(holdings[0], 153_600_000);
    assert_eq!(holdings[1], 288_000_000);
    assert_holdings_match_vaults(test);
}

/// A price account too short to hold a whole Pyth price update, here cut off
/// before its eight-byte `posted_slot` at offset 125, is refused with
/// `InvalidPriceFeed` and no tokens or shares move. Written whole again at the
/// same price, the same deposit mints its shares.
#[test]
fn test_truncated_price_feed_rejected() {
    let test = &mut new_test();
    setup_full(test);
    standard_fund(test);

    let amount = 1_000_000u64; // 1 USDC
    let user = fund_user(test, amount);
    let mut data = vec![0u8; 125];
    data[40] = 1; // VerificationLevel::Full
    data[73..81].copy_from_slice(&NVDA_PRICE.to_le_bytes());
    data[89..93].copy_from_slice(&(-8i32).to_le_bytes());
    data[93..101].copy_from_slice(&NOW.to_le_bytes());
    write_price_feed_account(test, NVDA_FEED, data);

    let before = balances(test, &[user.usdc, user.share]);
    test.send(deposit_instruction(&user, amount, deposit_remaining(test)))
        .fails_with(FundError::InvalidPriceFeed);
    assert_eq!(
        balances(test, &[user.usdc, user.share]),
        before,
        "no tokens or shares moved"
    );

    write_price_feed(test, NVDA_FEED, NVDA_PRICE, -8, NOW, 1);
    do_deposit(test, &user, amount);
    assert_eq!(test.tokens(user.share), amount - LOCKED_SHARES);
}

/// Pyth reports a price as a signed integer. A price of zero values an asset at
/// nothing, and a negative one below nothing, so Bob's deposit would be priced
/// against a NAV missing Alice's NVDAx. Both are refused with `NegativePrice`
/// and no tokens or shares move. At NVDAx's $180 again, Bob's 480 USDC buys
/// 480,000,000 shares against Alice's 900 USDC and 900,000,000 shares.
#[test]
fn test_non_positive_price_rejected() {
    let test = &mut new_test();
    setup_full(test);
    standard_fund(test);

    let alice = fund_user(test, 900_000_000);
    do_deposit(test, &alice, 900_000_000);

    let bob = fund_user(test, 480_000_000);
    let before = balances(test, &[bob.usdc, bob.share]);
    for price in [0, -NVDA_PRICE] {
        write_price_feed(test, NVDA_FEED, price, -8, NOW, 1);
        let ix = deposit_instruction(&bob, 480_000_000, deposit_remaining(test));
        test.send(ix).fails_with(FundError::NegativePrice);
    }
    assert_eq!(
        balances(test, &[bob.usdc, bob.share]),
        before,
        "no tokens or shares moved"
    );

    write_price_feed(test, NVDA_FEED, NVDA_PRICE, -8, NOW, 1);
    do_deposit(test, &bob, 480_000_000);
    assert_eq!(test.tokens(bob.share), 480_000_000);
}

/// A price published more than 60 seconds ago is refused with
/// `StalePriceFeed` and no tokens or shares move. Both feeds were published at
/// `NOW`: at 61 seconds past it the deposit fails, and at exactly 60 the same
/// deposit mints its shares.
#[test]
fn test_stale_price_rejected() {
    let test = &mut new_test();
    setup_full(test);
    standard_fund(test);

    let amount = 1_000_000u64; // 1 USDC
    let user = fund_user(test, amount);
    let before = balances(test, &[user.usdc, user.share]);

    test.warp_to_timestamp(NOW + 61);
    test.send(deposit_instruction(&user, amount, deposit_remaining(test)))
        .fails_with(FundError::StalePriceFeed);
    assert_eq!(
        balances(test, &[user.usdc, user.share]),
        before,
        "no tokens or shares moved"
    );

    test.warp_to_timestamp(NOW + 60);
    do_deposit(test, &user, amount);
    assert_eq!(test.tokens(user.share), amount - LOCKED_SHARES);
}

/// Withdraw pays each asset to a token account the caller names, and each must
/// belong to the holder whose shares are burned. Alice naming Bob's TSLAx
/// account for her TSLAx is refused with `InvalidRecipient`: no shares are
/// burned and no tokens move. Named her own, the same withdrawal pays her all
/// but the locked shares' slice of 1.44 TSLAx and 3.0 NVDAx.
#[test]
fn test_withdraw_rejects_recipient_owned_by_someone_else() {
    let test = &mut new_test();
    setup_full(test);
    standard_fund(test);

    let alice = fund_user(test, 900_000_000);
    do_deposit(test, &alice, 900_000_000);
    let bob = fund_user(test, 0);

    let watched = [alice.share, alice.tsla, alice.nvda, bob.tsla];
    let before = balances(test, &watched);
    let ix = withdraw_to(
        test,
        &alice,
        900_000_000 - LOCKED_SHARES,
        bob.tsla,
        alice.nvda,
    );
    test.send(ix).fails_with(FundError::InvalidRecipient);
    assert_eq!(
        balances(test, &watched),
        before,
        "no tokens or shares moved"
    );

    do_withdraw(test, &alice, 900_000_000 - LOCKED_SHARES);
    assert_eq!(
        test.tokens(alice.tsla),
        143_999_840,
        "all but the locked shares' slice of 1.44 TSLAx"
    );
    assert_eq!(
        test.tokens(alice.nvda),
        299_999_666,
        "all but the locked shares' slice of 3 NVDAx"
    );
    assert_eq!(test.tokens(bob.tsla), 0);
}

/// The USDC leg of a withdrawal is paid to a USDC account that must belong to
/// the holder whose shares are burned, as each asset leg is. Alice naming Bob's
/// USDC account is refused with `InvalidRecipient`: no shares are burned and no
/// tokens move. Named her own, the same withdrawal succeeds.
#[test]
fn test_withdraw_rejects_usdc_recipient_owned_by_someone_else() {
    let test = &mut new_test();
    setup_full(test);
    standard_fund(test);

    let alice = fund_user(test, 900_000_000);
    do_deposit(test, &alice, 900_000_000);
    let bob = fund_user(test, 0);

    let watched = [alice.share, alice.usdc, alice.tsla, alice.nvda, bob.usdc];
    let before = balances(test, &watched);
    let mut ix = withdraw_to(
        test,
        &alice,
        900_000_000 - LOCKED_SHARES,
        alice.tsla,
        alice.nvda,
    );
    ix.user_usdc_account = bob.usdc;
    test.send(ix).fails_with(FundError::InvalidRecipient);
    assert_eq!(
        balances(test, &watched),
        before,
        "no tokens or shares moved"
    );

    do_withdraw(test, &alice, 900_000_000 - LOCKED_SHARES);
    assert_eq!(test.tokens(alice.share), 0);
    assert_eq!(test.tokens(bob.usdc), 0);
}

/// Each asset's recipient must hold that asset. Alice naming her own NVDAx
/// account for her TSLAx is refused with `InvalidRecipient`: no shares are
/// burned and no tokens move.
#[test]
fn test_withdraw_rejects_recipient_for_another_mint() {
    let test = &mut new_test();
    setup_full(test);
    standard_fund(test);

    let alice = fund_user(test, 900_000_000);
    do_deposit(test, &alice, 900_000_000);

    // Quasar 0.2.0 refuses an account passed twice, so the TSLAx recipient is
    // a second NVDAx account of Alice's rather than `alice.nvda` itself.
    let second_nvda = test.add(TokenAccount::new(NVDA_MINT, alice.owner));
    let watched = [alice.share, alice.tsla, alice.nvda];
    let before = balances(test, &watched);
    let ix = withdraw_to(
        test,
        &alice,
        900_000_000 - LOCKED_SHARES,
        second_nvda,
        alice.nvda,
    );
    test.send(ix).fails_with(FundError::InvalidRecipient);
    assert_eq!(
        balances(test, &watched),
        before,
        "no tokens or shares moved"
    );
}

/// Deposit mints shares to the share account the depositor names, which must
/// belong to the depositor. Bob naming Alice's share account is refused with
/// `InvalidRecipient`: Alice gains no shares and no tokens move. Named his own,
/// the same deposit mints Bob 480,000,000 shares.
#[test]
fn test_deposit_rejects_share_account_owned_by_someone_else() {
    let test = &mut new_test();
    setup_full(test);
    standard_fund(test);

    let alice = fund_user(test, 900_000_000);
    do_deposit(test, &alice, 900_000_000);
    let bob = fund_user(test, 480_000_000);

    let watched = [alice.share, bob.usdc, bob.share];
    let before = balances(test, &watched);
    let mut ix = deposit_instruction(&bob, 480_000_000, deposit_remaining(test));
    ix.depositor_share_account = alice.share;
    test.send(ix).fails_with(FundError::InvalidRecipient);
    assert_eq!(
        balances(test, &watched),
        before,
        "no tokens or shares moved"
    );

    do_deposit(test, &bob, 480_000_000);
    assert_eq!(test.tokens(bob.share), 480_000_000);
    assert_eq!(test.tokens(alice.share), 900_000_000 - LOCKED_SHARES);
}

/// The management fee is minted to a share account that must belong to the
/// fund's manager, since anyone may send `collect_fees`. A share account
/// belonging to Bob is refused with `InvalidRecipient` and no shares are
/// minted. Named the manager's, the same collection mints a year's 1% fee,
/// 10,000,000 shares.
#[test]
fn test_collect_fees_rejects_share_account_owned_by_someone_else() {
    let test = &mut new_test();
    setup_full(test);
    standard_fund(test);
    let alice = fund_user(test, 1_000_000_000);
    do_deposit(test, &alice, 1_000_000_000);
    let bob = fund_user(test, 0);

    test.warp_to_timestamp(NOW + SECONDS_PER_YEAR);
    let (manager_share, instruction) = collect_fees(test);
    let to_bob = CollectFeesInstruction {
        manager_share_account: bob.share,
        ..instruction
    };
    let before = balances(test, &[bob.share, manager_share]);
    test.send(to_bob).fails_with(FundError::InvalidRecipient);
    assert_eq!(
        balances(test, &[bob.share, manager_share]),
        before,
        "no shares minted"
    );

    test.send(instruction)
        .succeeds()
        .has_tokens(manager_share, 10_000_000);
    assert_eq!(test.tokens(bob.share), 0);
}

/// A standard-fund holder's position valued in USDC minor units at the test's
/// starting prices: USDC plus TSLAx at $250 and NVDAx at $180.
fn user_value_in_usdc(test: &Test, user: &User) -> u64 {
    let one_asset = 10u64.pow(u32::from(ASSET_DECIMALS));
    test.tokens(user.usdc)
        + test.tokens(user.tsla) * TSLA_RATE / one_asset
        + test.tokens(user.nvda) * NVDA_RATE / one_asset
}

/// The fund's net asset value in USDC minor units, from its recorded holdings
/// at the test's starting prices, each asset rounded up as `deposit` does.
fn recorded_nav(test: &Test) -> u64 {
    let (usdc_holdings, asset_holdings) = read_holdings(test);
    // Eight-decimal assets priced at exponent -8, into six-decimal USDC.
    let scale = 10u128.pow(u32::from(ASSET_DECIMALS) + 8 - u32::from(USDC_DECIMALS));
    let in_usdc = |amount: u64, price: i64| (amount as u128 * price as u128).div_ceil(scale);
    (usdc_holdings as u128
        + in_usdc(asset_holdings[0], TSLA_PRICE)
        + in_usdc(asset_holdings[1], NVDA_PRICE)) as u64
}

/// The share-price inflation attack that goes through `deposit` itself, so the
/// recorded holdings count every minor unit of it.
///
/// Recorded holdings stop a transfer straight into a vault from moving the
/// share price, but a deposit that mints no shares is a donation the program
/// records. Mallory gets the supply down to a single share she owns, then
/// deposits one minor unit less than that share is worth, again and again.
/// Each deposit mints `floor(amount * 1 / nav) = 0` shares and adds its USDC to
/// the holdings, so the one share roughly doubles in value every time and
/// costs her nothing: she owns the whole supply. Once the share is worth more
/// than Bob's deposit, his 1,000 USDC mints zero shares and belongs to her.
///
/// The program refuses a deposit that mints no shares, and keeps
/// `MINIMUM_SHARES` of the first deposit out of circulation, so the supply can
/// never be brought down to a handful of shares whose price one deposit moves.
#[test]
fn test_share_price_cannot_be_inflated_through_deposits() {
    let test = &mut new_test();
    setup_full(test);
    standard_fund(test);

    let victim_deposit = 1_000_000_000u64; // 1,000 USDC
    let attacker_funds = 10_000_000_000u64; // 10,000 USDC
    let attacker = fund_user(test, attacker_funds);

    // A deposit with no floor of its own on the shares it mints.
    let try_deposit = |test: &mut Test, user: &User, amount: u64| {
        let mut ix = deposit_instruction(user, amount, deposit_remaining(test));
        ix.minimum_shares = 0;
        test.send(ix).is_ok()
    };
    // Burn all but one of the attacker's shares, keeping the supply as small
    // as the program allows.
    let withdraw_down_to_one_share = |test: &mut Test| {
        let held = test.tokens(attacker.share);
        if held > 1 {
            let ix = withdraw_to(test, &attacker, held - 1, attacker.tsla, attacker.nvda);
            let _ = test.send(ix);
        }
    };

    // Open the fund with the smallest deposit the program accepts.
    if !try_deposit(test, &attacker, 1) {
        assert!(
            try_deposit(test, &attacker, MINIMUM_SHARES + 10),
            "the attacker's opening deposit"
        );
    }
    withdraw_down_to_one_share(test);

    // Grow the value of each share, then burn back down to one share. Ten
    // minor units is the smallest deposit whose two legs both buy something.
    // Once a share is worth more than that, deposit one minor unit less than a
    // share: it mints nothing. Until then, deposit just under two shares'
    // worth: it mints one share and overpays for it.
    for _ in 0..80 {
        let total_shares = test.read::<Fund>(&fund_pda(test)).total_shares;
        if recorded_nav(test) / total_shares > victim_deposit {
            break;
        }
        let share_price = recorded_nav(test).div_ceil(total_shares);
        let amount = if share_price > 10 {
            share_price - 1
        } else {
            (2 * share_price - 1).max(10)
        };
        try_deposit(test, &attacker, amount);
        withdraw_down_to_one_share(test);
    }

    // Bob deposits 1,000 USDC with no floor of his own, then redeems
    // whatever shares he was given.
    let victim = fund_user(test, victim_deposit);
    if try_deposit(test, &victim, victim_deposit) {
        let victim_shares = test.tokens(victim.share);
        if victim_shares > 0 {
            do_withdraw(test, &victim, victim_shares);
        }
    }
    let victim_value = user_value_in_usdc(test, &victim);
    assert!(
        victim_value + 1_000 >= victim_deposit,
        "victim got back {victim_value} of {victim_deposit}"
    );

    // Mallory redeems everything she holds: she is left with no more than she
    // started with.
    let held = test.tokens(attacker.share);
    if held > 0 {
        do_withdraw(test, &attacker, held);
    }
    let attacker_value = user_value_in_usdc(test, &attacker);
    assert!(
        attacker_value <= attacker_funds,
        "attacker turned {attacker_funds} into {attacker_value}"
    );
    assert_holdings_match_vaults(test);
}

/// A deposit worth less than one share mints `floor(amount * shares / nav) = 0`
/// shares. Accepting it would take the depositor's USDC and give nothing back,
/// which is also the donation the inflation attack above is built from, so the
/// program refuses it.
#[test]
fn test_deposit_rejects_zero_shares() {
    let test = &mut new_test();
    setup_full(test);
    standard_fund(test);

    let alice = fund_user(test, 1_000_000_000);
    do_deposit(test, &alice, 1_000_000_000);

    // NVDAx doubles, so a share is now worth more than one USDC minor unit.
    set_nvda_price(test, NVDA_PRICE * 2, NVDA_RATE * 2);
    let before = test.read::<Fund>(&fund_pda(test));

    // One minor unit: both deploy legs round to zero and are skipped, and it is
    // worth less than a share.
    let bob = fund_user(test, 1);
    let mut ix = deposit_instruction(&bob, 1, deposit_remaining(test));
    ix.minimum_shares = 0;
    test.send(ix).fails_with(FundError::ZeroSharesMinted);

    let after = test.read::<Fund>(&fund_pda(test));
    assert_eq!(after.total_shares, before.total_shares);
    assert_eq!(after.usdc_holdings, before.usdc_holdings);
    assert_eq!(test.tokens(bob.usdc), 1);
}

/// A fund's first deposit is priced 1:1 and locks `MINIMUM_SHARES` of itself:
/// they are counted in the supply and minted to nobody. A first deposit no
/// larger than that would leave its depositor with no shares, so it is refused.
#[test]
fn test_first_deposit_locks_minimum_shares() {
    let test = &mut new_test();
    setup_full(test);
    standard_fund(test);

    // A first deposit below the locked minimum must fail.
    for too_small in [1, LOCKED_SHARES - 1] {
        let user = fund_user(test, too_small);
        let mut ix = deposit_instruction(&user, too_small, deposit_remaining(test));
        ix.minimum_shares = 0;
        test.send(ix).fails_with(FundError::FirstDepositTooSmall);
    }
    // A first deposit that is all locked shares must fail.
    let user = fund_user(test, LOCKED_SHARES);
    let mut ix = deposit_instruction(&user, LOCKED_SHARES, deposit_remaining(test));
    ix.minimum_shares = 0;
    test.send(ix).fails_with(FundError::ZeroSharesMinted);
    let fund = test.read::<Fund>(&fund_pda(test));
    assert_eq!(fund.total_shares, 0);

    // 1 USDC: the supply is the whole deposit and the depositor holds all of it
    // but the locked shares, which no withdrawal can take out.
    let amount = 1_000_000u64;
    let user = fund_user(test, amount);
    let mut ix = deposit_instruction(&user, amount, deposit_remaining(test));
    ix.minimum_shares = amount - LOCKED_SHARES;
    test.send(ix).succeeds();
    let shares = test.tokens(user.share);
    assert_eq!(shares, amount - LOCKED_SHARES);
    let fund = test.read::<Fund>(&fund_pda(test));
    assert_eq!(fund.total_shares, amount);

    do_withdraw(test, &user, shares);
    let fund = test.read::<Fund>(&fund_pda(test));
    assert_eq!(fund.total_shares, LOCKED_SHARES);
    let (_, asset_holdings) = read_holdings(test);
    assert!(asset_holdings[0] > 0 && asset_holdings[1] > 0);
    assert_holdings_match_vaults(test);
}

/// A deposit's swaps can return less than the oracle price says, by up to the
/// fund's `max_slippage_bps`. Shares priced on the USDC the depositor sent
/// would give Bob shares for value the fund never received, and every holder
/// would share the loss. Shares are priced on what the swaps delivered, so the
/// loss is Bob's alone.
///
/// Alice deposits 900 USDC at router rates equal to the oracle prices: 1.44
/// TSLAx + 3.0 NVDAx, worth 900 USDC, and a supply of 900,000,000 shares. The
/// router's rates then move 1% above the oracle prices, inside the fund's 1%
/// slippage limit. Bob deposits 100 USDC:
///
/// - 40 USDC buys 0.15841584 TSLAx, worth 39.603960 USDC at the oracle's $250
/// - 60 USDC buys 0.33003300 NVDAx, worth 59.405940 USDC at the oracle's $180
///
/// The fund gained 99.009900 USDC of value, so Bob is minted 99,009,900
/// shares, not 100,000,000, and the shares that existed before his deposit are
/// still worth 900 USDC.
#[test]
fn test_deposit_prices_shares_on_value_received() {
    let test = &mut new_test();
    setup_full(test);
    standard_fund(test);

    let alice = fund_user(test, 900_000_000);
    do_deposit(test, &alice, 900_000_000);
    let shares_before = test.read::<Fund>(&fund_pda(test)).total_shares;
    assert_eq!(shares_before, 900_000_000);

    // The router now charges 1% more than the oracle price for both assets.
    set_router_rate(test, TSLA_MINT, 252_500_000);
    set_router_rate(test, NVDA_MINT, 181_800_000);

    // Bob's `minimum_shares` is checked against the shares his deposit mints
    // after the swaps: asking for one share more than 99,009,900 is refused.
    let bob = fund_user(test, 100_000_000);
    let mut instruction = deposit_instruction(&bob, 100_000_000, deposit_remaining(test));
    instruction.minimum_shares = 99_009_901;
    test.send(instruction)
        .fails_with(FundError::SlippageTooHigh);

    let mut instruction = deposit_instruction(&bob, 100_000_000, deposit_remaining(test));
    instruction.minimum_shares = 99_009_900;
    test.send(instruction).succeeds();
    assert_eq!(test.tokens(bob.share), 99_009_900);
    assert_eq!(test.tokens(alice.share), 900_000_000 - LOCKED_SHARES);

    // The fund's value at the oracle prices, floored: an eight-decimal asset
    // priced at exponent -8 into six-decimal USDC.
    let total_shares = test.read::<Fund>(&fund_pda(test)).total_shares;
    assert_eq!(total_shares, 999_009_900);
    let (usdc_holdings, asset_holdings) = read_holdings(test);
    assert_eq!(asset_holdings[0], 144_000_000 + 15_841_584);
    assert_eq!(asset_holdings[1], 300_000_000 + 33_003_300);
    let scale = 10u128.pow(u32::from(ASSET_DECIMALS) + 8 - u32::from(USDC_DECIMALS));
    let net_asset_value = usdc_holdings as u128
        + asset_holdings[0] as u128 * TSLA_PRICE as u128 / scale
        + asset_holdings[1] as u128 * NVDA_PRICE as u128 / scale;
    assert_eq!(net_asset_value, 999_009_900);

    // The 900,000,000 shares from before Bob's deposit are worth what they
    // were: 900 USDC. Bob's slippage did not reduce them.
    let value_of_earlier_shares = net_asset_value * shares_before as u128 / total_shares as u128;
    assert_eq!(value_of_earlier_shares, 900_000_000);
}
