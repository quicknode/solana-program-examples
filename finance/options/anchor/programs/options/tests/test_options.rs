use {
    anchor_lang::{
        solana_program::instruction::Instruction, system_program, AccountDeserialize, Address,
        Error as AnchorError, ErrorCode as AnchorErrorCode, InstructionData, ToAccountMetas,
    },
    anchor_v2_testing::{litesvm::LiteSVM, Keypair, Signer},
    litesvm::types::TransactionMetadata,
    options::{
        errors::OptionsError,
        instructions::write_option::OptionTerms,
        state::{Market as MarketState, OptionContract, OptionKind, OptionStatus},
    },
    // LiteSVM's get_sysvar / set_sysvar want the host-side Clock, not
    // pinocchio's on-chain one.
    solana_clock::Clock,
    solana_compute_budget::compute_budget_limits::MAX_COMPUTE_UNIT_LIMIT,
    solana_kite::{
        build_transaction_from_instructions, create_associated_token_account, create_token_mint,
        create_wallet, get_token_account_balance, get_transaction_config,
        mint_tokens_to_token_account, send_transaction_from_instructions,
    },
};

// The underlying is NVDAx (tokenized NVIDIA stock), which has 8 decimals,
// and the quote is USDC, which has 6: one NVDAx is 100_000_000 minor units
// and one USDC is 1_000_000.
const NVDAX_DECIMALS: u8 = 8;
const USDC_DECIMALS: u8 = 6;
const ONE_NVDAX: u64 = 100_000_000;
const ONE_USDC: u64 = 1_000_000;

// The venue charges 1% of every premium.
const FEE_BPS: u16 = 100;

// The number Maria gives her market. With her address it is part of the
// market's address.
const MARKET_ID: u64 = 1;

// The walkthrough's call: 5 NVDAx at a strike of 180 USDC each, 900 USDC in
// all, asking 25 USDC for the option, expiring a week out.
const CALL_UNDERLYING: u64 = 5 * ONE_NVDAX;
const CALL_STRIKE_AMOUNT: u64 = 900 * ONE_USDC;
const CALL_PREMIUM: u64 = 25 * ONE_USDC;
// And the put: 5 NVDAx at a strike of 150 USDC each, 750 USDC in all, asking
// 20 USDC.
const PUT_UNDERLYING: u64 = 5 * ONE_NVDAX;
const PUT_STRIKE_AMOUNT: u64 = 750 * ONE_USDC;
const PUT_PREMIUM: u64 = 20 * ONE_USDC;

const SECONDS_PER_DAY: i64 = 24 * 60 * 60;
const ONE_WEEK: i64 = 7 * SECONDS_PER_DAY;

// Every character starts with the standard wallet of 1,000 USDC; the story
// hands the writers 5 NVDAx.
const STANDARD_USDC: u64 = 1_000 * ONE_USDC;
const FIVE_NVDAX: u64 = 5 * ONE_NVDAX;

// The System Program's `AccountAlreadyInUse` error, returned when a
// transaction tries to create an account that already exists.
const ACCOUNT_ALREADY_IN_USE: u32 = 0;

// LiteSVM charges the default 5,000 lamports for each transaction's one
// signature.
const TRANSACTION_FEE: u64 = 5_000;

fn token_program_id() -> Address {
    "TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA"
        .parse()
        .unwrap()
}

fn ata_program_id() -> Address {
    "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL"
        .parse()
        .unwrap()
}

fn derive_ata(wallet: &Address, mint: &Address) -> Address {
    Address::find_program_address(
        &[wallet.as_ref(), token_program_id().as_ref(), mint.as_ref()],
        &ata_program_id(),
    )
    .0
}

/// A failed transaction reports its program error as `Custom(n)`. Matching
/// `n` checks that the transaction failed for the rule under test, not for
/// some unrelated reason.
fn assert_fails_with_code<T>(result: Result<T, String>, code: u32) {
    let Err(error) = result else {
        panic!("the transaction should have failed with error code {code}");
    };
    assert!(
        error.contains(&format!("Custom({code})")),
        "expected error code {code}, got: {error}"
    );
}

/// Anchor numbers a program's own errors from 6000 in declaration order;
/// `#[error_code]` generates the conversion.
fn assert_fails_with<T>(result: Result<T, String>, expected: OptionsError) {
    let AnchorError::Custom(code) = AnchorError::from(expected) else {
        panic!("a program error converts to a custom code");
    };
    assert_fails_with_code(result, code);
}

/// Anchor's own constraint errors, such as an `address =` mismatch, are
/// numbered below the program's and reported the same way.
fn assert_fails_with_anchor_error<T>(result: Result<T, String>, expected: AnchorErrorCode) {
    let AnchorError::Custom(code) = AnchorError::from(expected) else {
        panic!("a constraint error converts to a custom code");
    };
    assert_fails_with_code(result, code);
}

/// The address of the market `admin` creates for a pair of tokens with the
/// number `market_id`. The admin's address and the number are both seeds, so
/// no other wallet can create a market at this address.
fn market_address(
    underlying_mint: &Address,
    quote_mint: &Address,
    admin: &Address,
    market_id: u64,
) -> Address {
    Address::find_program_address(
        &[
            b"market",
            underlying_mint.as_ref(),
            quote_mint.as_ref(),
            admin.as_ref(),
            &market_id.to_le_bytes(),
        ],
        &options::id(),
    )
    .0
}

/// The addresses `initialize_market` creates: the market and its two vaults.
struct MarketAddresses {
    market: Address,
    underlying_vault: Address,
    quote_vault: Address,
}

/// Builds the `initialize_market` instruction `admin` would sign to open
/// market number `market_id` for a pair of tokens, and returns it with the
/// addresses it creates.
fn initialize_market_instruction(
    admin: &Address,
    underlying_mint: &Address,
    quote_mint: &Address,
    market_id: u64,
    fee_bps: u16,
    token_program: Address,
) -> (Instruction, MarketAddresses) {
    let market = market_address(underlying_mint, quote_mint, admin, market_id);
    let underlying_vault =
        Address::find_program_address(&[b"underlying_vault", market.as_ref()], &options::id()).0;
    let quote_vault =
        Address::find_program_address(&[b"quote_vault", market.as_ref()], &options::id()).0;
    let instruction = Instruction::new_with_bytes(
        options::id(),
        &options::instruction::InitializeMarket { market_id, fee_bps }.data(),
        options::accounts::InitializeMarketAccountConstraints {
            admin: *admin,
            market,
            underlying_mint: *underlying_mint,
            quote_mint: *quote_mint,
            underlying_vault,
            quote_vault,
            token_program,
            system_program: system_program::ID,
        }
        .to_account_metas(None),
    );
    (
        instruction,
        MarketAddresses {
            market,
            underlying_vault,
            quote_vault,
        },
    )
}

/// How many CPIs the transaction's one instruction made. The handlers here
/// call no program but the token program, so this is the number of token
/// transfers.
fn cpi_count(metadata: &TransactionMetadata) -> usize {
    metadata.inner_instructions[0].len()
}

/// The walkthrough's call, expiring at `expiry`.
fn call_terms(expiry: i64) -> OptionTerms {
    OptionTerms {
        kind: OptionKind::Call,
        underlying_amount: CALL_UNDERLYING,
        strike_amount: CALL_STRIKE_AMOUNT,
        premium: CALL_PREMIUM,
        expiry,
    }
}

/// One deployed venue plus the keys needed to drive it.
struct Venue {
    svm: LiteSVM,
    payer: Keypair,
    admin: Keypair,
    underlying_mint: Address,
    quote_mint: Address,
    market: Address,
    underlying_vault: Address,
    quote_vault: Address,
}

/// A character with a wallet and both token accounts.
struct Person {
    keypair: Keypair,
    underlying: Address,
    quote: Address,
}

impl Person {
    fn pubkey(&self) -> Address {
        self.keypair.pubkey()
    }
}

impl Venue {
    fn new() -> Venue {
        Venue::try_new(FEE_BPS, false).expect("market initialization should succeed")
    }

    /// Like `new`, but surfaces an `initialize_market` rejection instead of
    /// panicking, so tests can probe the parameter validation. `same_mint`
    /// passes the underlying mint as the quote mint too.
    fn try_new(fee_bps: u16, same_mint: bool) -> Result<Venue, String> {
        let mut svm = anchor_v2_testing::svm();
        svm.add_program(
            options::id(),
            include_bytes!("../../../target/deploy/options.so"),
        )
        .unwrap();

        let payer = create_wallet(&mut svm, 100_000_000_000).unwrap();
        let admin = create_wallet(&mut svm, 100_000_000_000).unwrap();
        let underlying_mint =
            create_token_mint(&mut svm, &admin, NVDAX_DECIMALS, None, None).unwrap();
        let quote_mint = if same_mint {
            underlying_mint
        } else {
            create_token_mint(&mut svm, &admin, USDC_DECIMALS, None, None).unwrap()
        };

        let (
            initialize_market,
            MarketAddresses {
                market,
                underlying_vault,
                quote_vault,
            },
        ) = initialize_market_instruction(
            &admin.pubkey(),
            &underlying_mint,
            &quote_mint,
            MARKET_ID,
            fee_bps,
            token_program_id(),
        );
        send_transaction_from_instructions(
            &mut svm,
            vec![initialize_market],
            &[&admin],
            &admin.pubkey(),
            None,
        )
        .map_err(|error| format!("{error:?}"))?;

        Ok(Venue {
            svm,
            payer,
            admin,
            underlying_mint,
            quote_mint,
            market,
            underlying_vault,
            quote_vault,
        })
    }

    /// `admin` opens market number `market_id` for this venue's pair of
    /// tokens, charging `fee_bps`. Returns the new market's address.
    fn create_market(
        &mut self,
        admin: &Keypair,
        market_id: u64,
        fee_bps: u16,
    ) -> Result<Address, String> {
        let (instruction, addresses) = initialize_market_instruction(
            &admin.pubkey(),
            &self.underlying_mint,
            &self.quote_mint,
            market_id,
            fee_bps,
            token_program_id(),
        );
        self.send(instruction, admin)?;
        Ok(addresses.market)
    }

    /// The state of any market, not only the venue's own.
    fn market_state_at(&self, market: &Address) -> MarketState {
        let account = self.svm.get_account(market).expect("the market exists");
        MarketState::try_deserialize(&mut account.data.as_slice()).unwrap()
    }

    fn market_state(&self) -> MarketState {
        let account = self.svm.get_account(&self.market).unwrap();
        MarketState::try_deserialize(&mut account.data.as_slice()).unwrap()
    }

    fn option_pda(&self, writer: &Address, id: u64) -> Address {
        Address::find_program_address(
            &[
                b"option",
                self.market.as_ref(),
                writer.as_ref(),
                &id.to_le_bytes(),
            ],
            &options::id(),
        )
        .0
    }

    fn option_state(&self, option: &Address) -> OptionContract {
        let account = self.svm.get_account(option).unwrap();
        OptionContract::try_deserialize(&mut account.data.as_slice()).unwrap()
    }

    fn option_exists(&self, option: &Address) -> bool {
        self.svm
            .get_account(option)
            .map(|account| !account.data.is_empty())
            .unwrap_or(false)
    }

    fn lamports(&self, address: &Address) -> u64 {
        self.svm
            .get_account(address)
            .map(|account| account.lamports)
            .unwrap_or(0)
    }

    fn now(&self) -> i64 {
        self.svm.get_sysvar::<Clock>().unix_timestamp
    }

    /// Move the clock to `unix_timestamp`. Also expires the blockhash, so a
    /// retried instruction after the warp is not dropped as a duplicate.
    fn warp_to(&mut self, unix_timestamp: i64) {
        let mut clock: Clock = self.svm.get_sysvar();
        clock.unix_timestamp = unix_timestamp;
        self.svm.set_sysvar(&clock);
        self.svm.expire_blockhash();
    }

    /// A character holding `underlying` and `quote` minor units in their
    /// associated token accounts. Every character gets one SOL's worth of
    /// lamports and change for rent and fees.
    fn person(&mut self, underlying: u64, quote: u64) -> Person {
        self.person_with_accounts(underlying, quote, true)
    }

    /// A character with a quote account only, as a put writer who has never
    /// held the underlying would be. `underlying` is the address their
    /// underlying associated token account would have; nothing exists there.
    fn person_without_underlying_account(&mut self, quote: u64) -> Person {
        self.person_with_accounts(0, quote, false)
    }

    fn person_with_accounts(
        &mut self,
        underlying: u64,
        quote: u64,
        with_underlying_account: bool,
    ) -> Person {
        let keypair = create_wallet(&mut self.svm, 10_000_000_000).unwrap();
        let underlying_account = if with_underlying_account {
            create_associated_token_account(
                &mut self.svm,
                &keypair.pubkey(),
                &self.underlying_mint,
                &self.payer,
                None,
            )
            .unwrap()
        } else {
            derive_ata(&keypair.pubkey(), &self.underlying_mint)
        };
        let quote_account = create_associated_token_account(
            &mut self.svm,
            &keypair.pubkey(),
            &self.quote_mint,
            &self.payer,
            None,
        )
        .unwrap();
        if underlying > 0 {
            mint_tokens_to_token_account(
                &mut self.svm,
                &self.underlying_mint,
                &underlying_account,
                underlying,
                &self.admin,
                None,
            )
            .unwrap();
        }
        if quote > 0 {
            mint_tokens_to_token_account(
                &mut self.svm,
                &self.quote_mint,
                &quote_account,
                quote,
                &self.admin,
                None,
            )
            .unwrap();
        }
        Person {
            keypair,
            underlying: underlying_account,
            quote: quote_account,
        }
    }

    fn balance(&self, token_account: &Address) -> u64 {
        get_token_account_balance(&self.svm, token_account).unwrap()
    }

    /// The token authority of a token account: bytes 32..64 of the SPL Token
    /// account layout.
    fn token_authority(&self, token_account: &Address) -> Address {
        let account = self.svm.get_account(token_account).unwrap();
        Address::try_from(&account.data[32..64]).unwrap()
    }

    /// Send one instruction, signed and paid for by `signer`, and return the
    /// transaction's metadata: its logs and the CPIs the handler made. A
    /// failure carries the transaction error, which names the program error
    /// as `Custom(n)`.
    fn send(
        &mut self,
        instruction: Instruction,
        signer: &Keypair,
    ) -> Result<TransactionMetadata, String> {
        let transaction = build_transaction_from_instructions(
            &self.svm,
            &[instruction],
            &[signer],
            &signer.pubkey(),
            get_transaction_config(MAX_COMPUTE_UNIT_LIMIT),
        )
        .unwrap();
        self.svm
            .send_transaction(transaction)
            .map_err(|failed| format!("{:?}", failed.err))
    }

    fn write_option(
        &mut self,
        writer: &Person,
        id: u64,
        terms: OptionTerms,
    ) -> Result<Address, String> {
        let option = self.option_pda(&writer.pubkey(), id);
        let instruction = Instruction::new_with_bytes(
            options::id(),
            &options::instruction::WriteOption { id, terms }.data(),
            options::accounts::WriteOptionAccountConstraints {
                writer: writer.pubkey(),
                market: self.market,
                option,
                underlying_mint: self.underlying_mint,
                quote_mint: self.quote_mint,
                underlying_vault: self.underlying_vault,
                quote_vault: self.quote_vault,
                writer_underlying: writer.underlying,
                writer_quote: writer.quote,
                token_program: token_program_id(),
                associated_token_program: ata_program_id(),
                system_program: system_program::ID,
            }
            .to_account_metas(None),
        );
        self.send(instruction, &writer.keypair).map(|_| option)
    }

    /// The walkthrough's call, written by `writer`, expiring one week out.
    fn write_call(&mut self, writer: &Person) -> Address {
        let expiry = self.now() + ONE_WEEK;
        self.write_option(writer, 1, call_terms(expiry))
            .expect("writing the call should succeed")
    }

    /// The walkthrough's put, written by `writer`, expiring one week out.
    fn write_put(&mut self, writer: &Person) -> Address {
        let expiry = self.now() + ONE_WEEK;
        self.write_option(
            writer,
            2,
            OptionTerms {
                kind: OptionKind::Put,
                underlying_amount: PUT_UNDERLYING,
                strike_amount: PUT_STRIKE_AMOUNT,
                premium: PUT_PREMIUM,
                expiry,
            },
        )
        .expect("writing the put should succeed")
    }

    /// The terms a buyer reads from an option's account before signing a
    /// purchase.
    fn listed_terms(&self, option: &Address) -> OptionTerms {
        let state = self.option_state(option);
        OptionTerms {
            kind: state.kind,
            underlying_amount: state.underlying_amount,
            strike_amount: state.strike_amount,
            premium: state.premium,
            expiry: state.expiry,
        }
    }

    /// Buy `option` at the terms it is listed with now.
    fn buy_option(
        &mut self,
        buyer: &Person,
        writer: &Address,
        option: &Address,
    ) -> Result<TransactionMetadata, String> {
        let terms = self.listed_terms(option);
        self.buy_option_with_terms(buyer, writer, option, terms)
    }

    /// Buy `option`, agreeing to `terms`: the terms the buyer saw, which the
    /// option may no longer have by the time the purchase lands.
    fn buy_option_with_terms(
        &mut self,
        buyer: &Person,
        writer: &Address,
        option: &Address,
        terms: OptionTerms,
    ) -> Result<TransactionMetadata, String> {
        let instruction = Instruction::new_with_bytes(
            options::id(),
            &options::instruction::BuyOption { terms }.data(),
            options::accounts::BuyOptionAccountConstraints {
                buyer: buyer.pubkey(),
                writer: *writer,
                market: self.market,
                option: *option,
                quote_mint: self.quote_mint,
                quote_vault: self.quote_vault,
                buyer_quote: buyer.quote,
                writer_quote: derive_ata(writer, &self.quote_mint),
                token_program: token_program_id(),
            }
            .to_account_metas(None),
        );
        self.send(instruction, &buyer.keypair)
    }

    fn cancel_option(
        &mut self,
        writer: &Person,
        option: &Address,
    ) -> Result<TransactionMetadata, String> {
        let instruction = Instruction::new_with_bytes(
            options::id(),
            &options::instruction::CancelOption {}.data(),
            options::accounts::CancelOptionAccountConstraints {
                writer: writer.pubkey(),
                market: self.market,
                option: *option,
                underlying_mint: self.underlying_mint,
                quote_mint: self.quote_mint,
                underlying_vault: self.underlying_vault,
                quote_vault: self.quote_vault,
                writer_underlying: writer.underlying,
                writer_quote: writer.quote,
                token_program: token_program_id(),
                associated_token_program: ata_program_id(),
                system_program: system_program::ID,
            }
            .to_account_metas(None),
        );
        self.send(instruction, &writer.keypair)
    }

    fn exercise_option(
        &mut self,
        holder: &Person,
        writer: &Address,
        option: &Address,
    ) -> Result<TransactionMetadata, String> {
        let instruction = Instruction::new_with_bytes(
            options::id(),
            &options::instruction::ExerciseOption {}.data(),
            options::accounts::ExerciseOptionAccountConstraints {
                holder: holder.pubkey(),
                writer: *writer,
                market: self.market,
                option: *option,
                underlying_mint: self.underlying_mint,
                quote_mint: self.quote_mint,
                underlying_vault: self.underlying_vault,
                quote_vault: self.quote_vault,
                holder_underlying: holder.underlying,
                holder_quote: holder.quote,
                token_program: token_program_id(),
                associated_token_program: ata_program_id(),
                system_program: system_program::ID,
            }
            .to_account_metas(None),
        );
        self.send(instruction, &holder.keypair)
    }

    fn collect_proceeds(
        &mut self,
        writer: &Person,
        option: &Address,
    ) -> Result<TransactionMetadata, String> {
        let instruction = Instruction::new_with_bytes(
            options::id(),
            &options::instruction::CollectProceeds {}.data(),
            options::accounts::CollectProceedsAccountConstraints {
                writer: writer.pubkey(),
                market: self.market,
                option: *option,
                underlying_mint: self.underlying_mint,
                quote_mint: self.quote_mint,
                underlying_vault: self.underlying_vault,
                quote_vault: self.quote_vault,
                writer_underlying: writer.underlying,
                writer_quote: writer.quote,
                token_program: token_program_id(),
                associated_token_program: ata_program_id(),
                system_program: system_program::ID,
            }
            .to_account_metas(None),
        );
        self.send(instruction, &writer.keypair)
    }

    fn reclaim_collateral(
        &mut self,
        writer: &Person,
        option: &Address,
    ) -> Result<TransactionMetadata, String> {
        let instruction = Instruction::new_with_bytes(
            options::id(),
            &options::instruction::ReclaimCollateral {}.data(),
            options::accounts::ReclaimCollateralAccountConstraints {
                writer: writer.pubkey(),
                market: self.market,
                option: *option,
                underlying_mint: self.underlying_mint,
                quote_mint: self.quote_mint,
                underlying_vault: self.underlying_vault,
                quote_vault: self.quote_vault,
                writer_underlying: writer.underlying,
                writer_quote: writer.quote,
                token_program: token_program_id(),
                associated_token_program: ata_program_id(),
                system_program: system_program::ID,
            }
            .to_account_metas(None),
        );
        self.send(instruction, &writer.keypair)
    }

    fn collect_fees_as(&mut self, signer: &Keypair) -> Result<TransactionMetadata, String> {
        let instruction = Instruction::new_with_bytes(
            options::id(),
            &options::instruction::CollectFees {}.data(),
            options::accounts::CollectFeesAccountConstraints {
                admin: signer.pubkey(),
                market: self.market,
                quote_mint: self.quote_mint,
                underlying_vault: self.underlying_vault,
                quote_vault: self.quote_vault,
                admin_quote: derive_ata(&signer.pubkey(), &self.quote_mint),
                token_program: token_program_id(),
                associated_token_program: ata_program_id(),
                system_program: system_program::ID,
            }
            .to_account_metas(None),
        );
        self.send(instruction, signer)
    }

    fn collect_fees(&mut self) -> Result<TransactionMetadata, String> {
        let admin = self.admin.insecure_clone();
        self.collect_fees_as(&admin)
    }

    /// The custody invariant: each vault holds exactly what the market owes.
    /// Nothing in these tests donates to a vault, so equality holds rather
    /// than the `>=` the program enforces.
    fn assert_vaults_match_ledger(&self) {
        let market = self.market_state();
        assert_eq!(
            self.balance(&self.underlying_vault),
            market.underlying_owed,
            "underlying vault must hold exactly the underlying owed"
        );
        assert_eq!(
            self.balance(&self.quote_vault),
            market.quote_owed + market.fees_owed,
            "quote vault must hold exactly the quote owed plus the fees owed"
        );
    }
}

// ===========================================================================
// The call: write, buy, exercise, collect
// ===========================================================================

/// The market account itself is the token authority of both vaults: there is
/// no separate signer, so every transfer out of a vault is signed with the
/// market's own seeds.
#[test]
fn test_market_owns_both_vaults() {
    let venue = Venue::new();
    assert_eq!(venue.token_authority(&venue.underlying_vault), venue.market);
    assert_eq!(venue.token_authority(&venue.quote_vault), venue.market);
}

/// Alice writes a covered call on her 5 NVDAx. The whole 5 NVDAx moves into
/// the vault at once; the option is listed for a 25 USDC premium.
#[test]
fn test_write_call_moves_underlying_into_vault() {
    let mut venue = Venue::new();
    let alice = venue.person(FIVE_NVDAX, STANDARD_USDC);

    let option = venue.write_call(&alice);

    assert_eq!(venue.balance(&alice.underlying), 0);
    assert_eq!(venue.balance(&venue.underlying_vault), FIVE_NVDAX);
    let state = venue.option_state(&option);
    assert_eq!(state.writer, alice.pubkey());
    assert_eq!(state.holder, Address::default());
    assert_eq!(state.kind, OptionKind::Call);
    assert_eq!(state.status, OptionStatus::Listed);
    assert_eq!(state.underlying_amount, CALL_UNDERLYING);
    assert_eq!(state.strike_amount, CALL_STRIKE_AMOUNT);
    assert_eq!(state.premium, CALL_PREMIUM);
    assert_eq!(venue.market_state().underlying_owed, FIVE_NVDAX);
    venue.assert_vaults_match_ledger();
}

/// Bob buys the option. He pays 25 USDC: 1% (0.25 USDC) to the venue, the rest
/// straight to Alice, as two transfers. The 5 NVDAx do not move.
#[test]
fn test_buy_option_pays_the_premium_minus_the_fee() {
    let mut venue = Venue::new();
    let alice = venue.person(FIVE_NVDAX, STANDARD_USDC);
    let bob = venue.person(0, STANDARD_USDC);
    let option = venue.write_call(&alice);

    let purchase = venue.buy_option(&bob, &alice.pubkey(), &option).unwrap();

    // One transfer to Alice, one to the vault.
    assert_eq!(cpi_count(&purchase), 2);
    let fee = 250_000; // 0.25 USDC
    assert_eq!(venue.balance(&bob.quote), STANDARD_USDC - CALL_PREMIUM);
    assert_eq!(
        venue.balance(&alice.quote),
        STANDARD_USDC + CALL_PREMIUM - fee
    );
    assert_eq!(venue.balance(&venue.quote_vault), fee);
    assert_eq!(venue.balance(&venue.underlying_vault), FIVE_NVDAX);
    let state = venue.option_state(&option);
    assert_eq!(state.holder, bob.pubkey());
    assert_eq!(state.status, OptionStatus::Held);
    assert_eq!(venue.market_state().fees_owed, fee);
    venue.assert_vaults_match_ledger();
}

/// A premium that is not a multiple of the rate: 10.000001 USDC at 1% is a
/// fee of 0.100001 USDC, 0.10000001 rounded up to the minor unit, and the
/// writer receives the premium minus the fee. The venue, not the writer,
/// takes the rounding unit.
#[test]
fn test_fee_rounds_up_and_the_writer_takes_the_remainder() {
    let mut venue = Venue::new();
    let alice = venue.person(FIVE_NVDAX, STANDARD_USDC);
    let bob = venue.person(0, STANDARD_USDC);
    let premium = 10 * ONE_USDC + 1;
    let terms = OptionTerms {
        premium,
        ..call_terms(venue.now() + ONE_WEEK)
    };
    let option = venue
        .write_option(&alice, 3, terms)
        .expect("writing the call should succeed");

    venue.buy_option(&bob, &alice.pubkey(), &option).unwrap();

    let fee = 100_001; // 0.100001 USDC
    assert_eq!(venue.balance(&bob.quote), STANDARD_USDC - premium);
    assert_eq!(venue.balance(&alice.quote), STANDARD_USDC + premium - fee);
    assert_eq!(venue.balance(&venue.quote_vault), fee);
    assert_eq!(venue.market_state().fees_owed, fee);
    venue.assert_vaults_match_ledger();
}

/// NVIDIA rallies past the strike offchain, so Bob exercises: he pays the
/// strike, 5 x 180 = 900 USDC, into the vault and takes the 5 NVDAx. The 900
/// USDC is now owed to Alice, and the underlying is no longer owed to anyone.
#[test]
fn test_exercise_call_swaps_the_strike_for_the_underlying() {
    let mut venue = Venue::new();
    let alice = venue.person(FIVE_NVDAX, STANDARD_USDC);
    let bob = venue.person(0, STANDARD_USDC);
    let option = venue.write_call(&alice);
    venue.buy_option(&bob, &alice.pubkey(), &option).unwrap();

    venue
        .exercise_option(&bob, &alice.pubkey(), &option)
        .unwrap();

    assert_eq!(venue.balance(&bob.underlying), FIVE_NVDAX);
    assert_eq!(
        venue.balance(&bob.quote),
        STANDARD_USDC - CALL_PREMIUM - CALL_STRIKE_AMOUNT
    );
    assert_eq!(venue.balance(&venue.underlying_vault), 0);
    assert_eq!(
        venue.balance(&venue.quote_vault),
        CALL_STRIKE_AMOUNT + 250_000
    );
    let market = venue.market_state();
    assert_eq!(market.underlying_owed, 0);
    assert_eq!(market.quote_owed, CALL_STRIKE_AMOUNT);
    assert_eq!(venue.option_state(&option).status, OptionStatus::Exercised);
    venue.assert_vaults_match_ledger();
}

/// Alice collects the 900 USDC Bob paid, and the option closes with
/// its rent back to her. She sold 5 NVDAx for 900 USDC plus the 24.75 USDC
/// premium she already had.
#[test]
fn test_collect_proceeds_pays_the_writer_and_closes_the_option() {
    let mut venue = Venue::new();
    let alice = venue.person(FIVE_NVDAX, STANDARD_USDC);
    let bob = venue.person(0, STANDARD_USDC);
    let option = venue.write_call(&alice);
    venue.buy_option(&bob, &alice.pubkey(), &option).unwrap();
    venue
        .exercise_option(&bob, &alice.pubkey(), &option)
        .unwrap();
    let alice_lamports_before = venue.svm.get_balance(&alice.pubkey()).unwrap();

    venue.collect_proceeds(&alice, &option).unwrap();

    assert_eq!(
        venue.balance(&alice.quote),
        STANDARD_USDC + 900 * ONE_USDC + CALL_PREMIUM - 250_000
    );
    assert_eq!(venue.balance(&alice.underlying), 0);
    assert!(!venue.option_exists(&option));
    assert!(
        venue.svm.get_balance(&alice.pubkey()).unwrap() > alice_lamports_before,
        "the option's rent must return to the writer"
    );
    let market = venue.market_state();
    assert_eq!(market.quote_owed, 0);
    assert_eq!(market.fees_owed, 250_000);
    venue.assert_vaults_match_ledger();
}

/// Maria sweeps the venue's fee. Only the 0.25 USDC of fees leaves the
/// vault; the strike payment sitting beside it stays owed to Alice.
#[test]
fn test_collect_fees_pays_only_the_fees_owed() {
    let mut venue = Venue::new();
    let alice = venue.person(FIVE_NVDAX, STANDARD_USDC);
    let bob = venue.person(0, STANDARD_USDC);
    let option = venue.write_call(&alice);
    venue.buy_option(&bob, &alice.pubkey(), &option).unwrap();
    venue
        .exercise_option(&bob, &alice.pubkey(), &option)
        .unwrap();

    venue.collect_fees().unwrap();

    let admin_quote = derive_ata(&venue.admin.pubkey(), &venue.quote_mint);
    assert_eq!(venue.balance(&admin_quote), 250_000);
    assert_eq!(venue.balance(&venue.quote_vault), 900 * ONE_USDC);
    assert_eq!(venue.market_state().fees_owed, 0);
    venue.assert_vaults_match_ledger();

    // Nothing left to sweep. A fresh blockhash, or the retry would be dropped
    // as a duplicate of the sweep above instead of reaching the handler.
    venue.svm.expire_blockhash();
    assert_fails_with(venue.collect_fees(), OptionsError::NothingToCollect);
}

// ===========================================================================
// The put, and the option that expires unexercised
// ===========================================================================

/// Carol writes a cash-secured put on 5 NVDAx at a 150 strike: 750 USDC of
/// collateral. Dave buys it for 20 USDC. NVIDIA falls below the strike
/// offchain, so Dave delivers his 5 NVDAx and takes the 750 USDC; Carol
/// collects the shares. Every amount is one the option stores.
#[test]
fn test_put_lifecycle_delivers_the_underlying_for_the_strike() {
    let mut venue = Venue::new();
    let carol = venue.person(0, STANDARD_USDC);
    let dave = venue.person(FIVE_NVDAX, STANDARD_USDC);

    let option = venue.write_put(&carol);
    let collateral = 750 * ONE_USDC;
    assert_eq!(venue.balance(&carol.quote), STANDARD_USDC - collateral);
    assert_eq!(venue.balance(&venue.quote_vault), collateral);
    assert_eq!(venue.market_state().quote_owed, collateral);
    venue.assert_vaults_match_ledger();

    venue.buy_option(&dave, &carol.pubkey(), &option).unwrap();
    let fee = 200_000; // 1% of 20 USDC
    assert_eq!(
        venue.balance(&carol.quote),
        STANDARD_USDC - collateral + PUT_PREMIUM - fee
    );
    assert_eq!(venue.balance(&dave.quote), STANDARD_USDC - PUT_PREMIUM);
    venue.assert_vaults_match_ledger();

    venue
        .exercise_option(&dave, &carol.pubkey(), &option)
        .unwrap();
    assert_eq!(venue.balance(&dave.underlying), 0);
    assert_eq!(
        venue.balance(&dave.quote),
        STANDARD_USDC - PUT_PREMIUM + collateral
    );
    assert_eq!(venue.balance(&venue.underlying_vault), FIVE_NVDAX);
    assert_eq!(venue.balance(&venue.quote_vault), fee);
    let market = venue.market_state();
    assert_eq!(market.underlying_owed, FIVE_NVDAX);
    assert_eq!(market.quote_owed, 0);
    venue.assert_vaults_match_ledger();

    venue.collect_proceeds(&carol, &option).unwrap();
    assert_eq!(venue.balance(&carol.underlying), FIVE_NVDAX);
    assert_eq!(venue.market_state().underlying_owed, 0);
    assert!(!venue.option_exists(&option));
    venue.assert_vaults_match_ledger();
}

/// Bob never exercises. Once the expiry passes, Alice takes her 5 NVDAx back
/// and keeps the premium: the writer's whole return on an option that expires
/// out of the money. Bob is left with nothing to claim.
#[test]
fn test_reclaim_collateral_after_expiry_returns_it_to_the_writer() {
    let mut venue = Venue::new();
    let alice = venue.person(FIVE_NVDAX, STANDARD_USDC);
    let bob = venue.person(0, STANDARD_USDC);
    let option = venue.write_call(&alice);
    venue.buy_option(&bob, &alice.pubkey(), &option).unwrap();
    let expiry = venue.option_state(&option).expiry;

    venue.warp_to(expiry);
    venue.reclaim_collateral(&alice, &option).unwrap();

    assert_eq!(venue.balance(&alice.underlying), FIVE_NVDAX);
    assert_eq!(
        venue.balance(&alice.quote),
        STANDARD_USDC + CALL_PREMIUM - 250_000
    );
    assert_eq!(venue.balance(&bob.quote), STANDARD_USDC - CALL_PREMIUM);
    assert!(!venue.option_exists(&option));
    assert_eq!(venue.market_state().underlying_owed, 0);
    venue.assert_vaults_match_ledger();
}

/// Dave never exercises: the week passes above the 150 strike. At expiry
/// Carol takes her 750 USDC of collateral back, keeping the 19.80 USDC of
/// premium, and the option closes with its rent back to her. Dave keeps his
/// 5 NVDAx and is out the 20 USDC he paid; the venue's 0.20 USDC fee stays in
/// the vault for Maria.
#[test]
fn test_reclaim_collateral_after_expiry_returns_the_strike_to_the_put_writer() {
    let mut venue = Venue::new();
    let carol = venue.person(0, STANDARD_USDC);
    let dave = venue.person(FIVE_NVDAX, STANDARD_USDC);
    let option = venue.write_put(&carol);
    venue.buy_option(&dave, &carol.pubkey(), &option).unwrap();
    let fee = 200_000; // 1% of 20 USDC
    let expiry = venue.option_state(&option).expiry;
    let carol_lamports_before = venue.svm.get_balance(&carol.pubkey()).unwrap();

    venue.warp_to(expiry);
    venue.reclaim_collateral(&carol, &option).unwrap();

    assert_eq!(
        venue.balance(&carol.quote),
        STANDARD_USDC + PUT_PREMIUM - fee
    );
    assert_eq!(venue.balance(&carol.underlying), 0);
    assert_eq!(venue.balance(&dave.quote), STANDARD_USDC - PUT_PREMIUM);
    assert_eq!(venue.balance(&dave.underlying), FIVE_NVDAX);
    assert_eq!(venue.balance(&venue.quote_vault), fee);
    assert_eq!(venue.balance(&venue.underlying_vault), 0);
    assert!(!venue.option_exists(&option));
    assert!(
        venue.svm.get_balance(&carol.pubkey()).unwrap() > carol_lamports_before,
        "the option's rent must return to the writer"
    );
    let market = venue.market_state();
    assert_eq!(market.quote_owed, 0);
    assert_eq!(market.underlying_owed, 0);
    assert_eq!(market.fees_owed, fee);
    venue.assert_vaults_match_ledger();
}

/// Carol has never held NVDAx, so she has no NVDAx account. Writing the put
/// creates it at her expense: her lamports pay the option's rent, the new
/// account's rent and the fee, and nothing else. Dave buys, never exercises,
/// and at expiry Carol reclaims her 750 USDC; the option's rent comes back to
/// her to the lamport.
#[test]
fn test_put_writer_without_an_underlying_account_writes_and_reclaims() {
    let mut venue = Venue::new();
    let carol = venue.person_without_underlying_account(STANDARD_USDC);
    let dave = venue.person(FIVE_NVDAX, STANDARD_USDC);
    assert!(venue.svm.get_account(&carol.underlying).is_none());
    let carol_lamports_before_write = venue.lamports(&carol.pubkey());

    let option = venue.write_put(&carol);

    let underlying_account_rent = venue.lamports(&carol.underlying);
    let option_rent = venue.lamports(&option);
    assert!(underlying_account_rent > 0);
    assert_eq!(venue.balance(&carol.underlying), 0);
    assert_eq!(
        venue.lamports(&carol.pubkey()),
        carol_lamports_before_write - option_rent - underlying_account_rent - TRANSACTION_FEE
    );
    let collateral = PUT_STRIKE_AMOUNT;
    assert_eq!(venue.balance(&carol.quote), STANDARD_USDC - collateral);
    assert_eq!(venue.balance(&venue.quote_vault), collateral);
    venue.assert_vaults_match_ledger();

    venue.buy_option(&dave, &carol.pubkey(), &option).unwrap();
    let fee = 200_000; // 1% of 20 USDC
    let expiry = venue.option_state(&option).expiry;
    venue.warp_to(expiry);
    let carol_lamports_before_reclaim = venue.lamports(&carol.pubkey());

    venue.reclaim_collateral(&carol, &option).unwrap();

    assert_eq!(
        venue.balance(&carol.quote),
        STANDARD_USDC + PUT_PREMIUM - fee
    );
    assert_eq!(venue.balance(&carol.underlying), 0);
    assert_eq!(venue.balance(&dave.quote), STANDARD_USDC - PUT_PREMIUM);
    assert_eq!(venue.balance(&dave.underlying), FIVE_NVDAX);
    assert_eq!(venue.balance(&venue.quote_vault), fee);
    assert!(!venue.option_exists(&option));
    assert_eq!(
        venue.lamports(&carol.pubkey()),
        carol_lamports_before_reclaim + option_rent - TRANSACTION_FEE
    );
    let market = venue.market_state();
    assert_eq!(market.quote_owed, 0);
    assert_eq!(market.underlying_owed, 0);
    assert_eq!(market.fees_owed, fee);
    venue.assert_vaults_match_ledger();
}

/// Carol, with no NVDAx account, writes a put nobody buys and withdraws it.
/// Her 750 USDC comes back, the option closes with its rent back to her to
/// the lamport, and the NVDAx account the write created for her stays hers.
#[test]
fn test_put_writer_without_an_underlying_account_writes_and_cancels() {
    let mut venue = Venue::new();
    let carol = venue.person_without_underlying_account(STANDARD_USDC);
    assert!(venue.svm.get_account(&carol.underlying).is_none());

    let option = venue.write_put(&carol);
    assert_eq!(venue.balance(&carol.underlying), 0);
    assert_eq!(
        venue.balance(&carol.quote),
        STANDARD_USDC - PUT_STRIKE_AMOUNT
    );
    let option_rent = venue.lamports(&option);
    let carol_lamports_before_cancel = venue.lamports(&carol.pubkey());

    venue.cancel_option(&carol, &option).unwrap();

    assert_eq!(venue.balance(&carol.quote), STANDARD_USDC);
    assert_eq!(venue.balance(&carol.underlying), 0);
    assert_eq!(venue.balance(&venue.quote_vault), 0);
    assert!(!venue.option_exists(&option));
    assert_eq!(
        venue.lamports(&carol.pubkey()),
        carol_lamports_before_cancel + option_rent - TRANSACTION_FEE
    );
    assert_eq!(venue.market_state().quote_owed, 0);
    venue.assert_vaults_match_ledger();
}

// ===========================================================================
// The expiry boundary, from both sides
// ===========================================================================

/// The holder may exercise while now < expiry. One second before expiry the
/// exercise goes through; at expiry it is refused.
#[test]
fn test_exercise_is_allowed_up_to_but_not_at_expiry() {
    let mut venue = Venue::new();
    let alice = venue.person(FIVE_NVDAX, STANDARD_USDC);
    let bob = venue.person(0, STANDARD_USDC);
    let option = venue.write_call(&alice);
    venue.buy_option(&bob, &alice.pubkey(), &option).unwrap();
    let expiry = venue.option_state(&option).expiry;

    venue.warp_to(expiry);
    assert_fails_with(
        venue.exercise_option(&bob, &alice.pubkey(), &option),
        OptionsError::OptionExpired,
    );

    venue.warp_to(expiry - 1);
    venue
        .exercise_option(&bob, &alice.pubkey(), &option)
        .expect("exercise one second before expiry must succeed");
}

/// The writer may reclaim once now >= expiry, and not one second earlier.
#[test]
fn test_reclaim_is_refused_before_expiry() {
    let mut venue = Venue::new();
    let alice = venue.person(FIVE_NVDAX, STANDARD_USDC);
    let bob = venue.person(0, STANDARD_USDC);
    let option = venue.write_call(&alice);
    venue.buy_option(&bob, &alice.pubkey(), &option).unwrap();
    let expiry = venue.option_state(&option).expiry;

    venue.warp_to(expiry - 1);
    assert_fails_with(
        venue.reclaim_collateral(&alice, &option),
        OptionsError::OptionNotExpired,
    );

    venue.warp_to(expiry);
    venue
        .reclaim_collateral(&alice, &option)
        .expect("reclaim at expiry must succeed");
}

/// An expired option cannot be bought: nobody can pay for a right that can no
/// longer be exercised.
#[test]
fn test_buy_is_refused_after_expiry() {
    let mut venue = Venue::new();
    let alice = venue.person(FIVE_NVDAX, STANDARD_USDC);
    let bob = venue.person(0, STANDARD_USDC);
    let option = venue.write_call(&alice);
    let expiry = venue.option_state(&option).expiry;

    venue.warp_to(expiry);
    assert_fails_with(
        venue.buy_option(&bob, &alice.pubkey(), &option),
        OptionsError::OptionExpired,
    );
}

// ===========================================================================
// Cancel: the writer's exit from an unsold option
// ===========================================================================

/// An unsold option can be withdrawn at any time, collateral back, account
/// closed. Without this, an option nobody buys would leave the writer's tokens
/// in the vault forever.
#[test]
fn test_cancel_unsold_option_returns_the_collateral() {
    let mut venue = Venue::new();
    let alice = venue.person(FIVE_NVDAX, STANDARD_USDC);
    let option = venue.write_call(&alice);

    venue.cancel_option(&alice, &option).unwrap();

    assert_eq!(venue.balance(&alice.underlying), FIVE_NVDAX);
    assert_eq!(venue.balance(&venue.underlying_vault), 0);
    assert!(!venue.option_exists(&option));
    venue.assert_vaults_match_ledger();
}

/// An unsold option that expired is still the writer's to cancel: there is no
/// holder whose rights the cancel would cut short.
#[test]
fn test_cancel_unsold_option_works_after_expiry() {
    let mut venue = Venue::new();
    let carol = venue.person(0, STANDARD_USDC);
    let option = venue.write_put(&carol);
    let expiry = venue.option_state(&option).expiry;

    venue.warp_to(expiry + SECONDS_PER_DAY);
    venue.cancel_option(&carol, &option).unwrap();

    assert_eq!(venue.balance(&carol.quote), STANDARD_USDC);
    assert_eq!(venue.market_state().quote_owed, 0);
    venue.assert_vaults_match_ledger();
}

/// Once sold, the collateral belongs to the deal: the writer cannot pull it
/// out from under the holder.
#[test]
fn test_cancel_is_refused_once_sold() {
    let mut venue = Venue::new();
    let alice = venue.person(FIVE_NVDAX, STANDARD_USDC);
    let bob = venue.person(0, STANDARD_USDC);
    let option = venue.write_call(&alice);
    venue.buy_option(&bob, &alice.pubkey(), &option).unwrap();

    assert_fails_with(
        venue.cancel_option(&alice, &option),
        OptionsError::OptionNotListed,
    );
    assert_eq!(venue.balance(&venue.underlying_vault), FIVE_NVDAX);
}

// ===========================================================================
// Who may do what
// ===========================================================================

#[test]
fn test_buy_is_refused_once_sold() {
    let mut venue = Venue::new();
    let alice = venue.person(FIVE_NVDAX, STANDARD_USDC);
    let bob = venue.person(0, STANDARD_USDC);
    let carol = venue.person(0, STANDARD_USDC);
    let option = venue.write_call(&alice);
    venue.buy_option(&bob, &alice.pubkey(), &option).unwrap();

    assert_fails_with(
        venue.buy_option(&carol, &alice.pubkey(), &option),
        OptionsError::OptionNotListed,
    );
    assert_eq!(venue.option_state(&option).holder, bob.pubkey());
}

/// The switched-option attack: Bob reads Alice's call and signs a purchase at
/// those terms. Before it lands, Alice cancels and writes a new option at the
/// same address (the same `id`) on worse terms: a higher premium, fewer
/// shares, a higher strike, or a sooner expiry. Each time, Bob's purchase is
/// refused with `OptionTermsChanged`, and no USDC moves.
#[test]
fn test_buy_option_refuses_a_switched_option() {
    let mut venue = Venue::new();
    let alice = venue.person(FIVE_NVDAX, STANDARD_USDC);
    let bob = venue.person(0, STANDARD_USDC);
    let option = venue.write_call(&alice);
    let seen = venue.listed_terms(&option);

    let switches = [
        OptionTerms {
            premium: 2 * CALL_PREMIUM,
            ..seen
        },
        OptionTerms {
            underlying_amount: ONE_NVDAX,
            ..seen
        },
        OptionTerms {
            strike_amount: CALL_STRIKE_AMOUNT + 100 * ONE_USDC,
            ..seen
        },
        OptionTerms {
            expiry: seen.expiry - SECONDS_PER_DAY,
            ..seen
        },
    ];
    for switched in switches {
        // A fresh blockhash, or the identical cancel and purchase would be
        // dropped as duplicates of the previous round's.
        venue.svm.expire_blockhash();
        venue.cancel_option(&alice, &option).unwrap();
        let rewritten = venue.write_option(&alice, 1, switched).unwrap();
        assert_eq!(rewritten, option);

        assert_fails_with(
            venue.buy_option_with_terms(&bob, &alice.pubkey(), &option, seen),
            OptionsError::OptionTermsChanged,
        );
        assert_eq!(venue.balance(&bob.quote), STANDARD_USDC);
        assert_eq!(venue.balance(&alice.quote), STANDARD_USDC);
        assert_eq!(venue.balance(&venue.quote_vault), 0);
        let state = venue.option_state(&option);
        assert_eq!(state.status, OptionStatus::Listed);
        assert_eq!(state.holder, Address::default());
        assert_eq!(venue.market_state().fees_owed, 0);
        venue.assert_vaults_match_ledger();
    }
}

/// The kind switch: Bob reads Alice's call and signs a purchase at those
/// terms. Before it lands, Alice cancels and writes a put at the same address
/// (the same `id`) with every amount and the expiry unchanged, so only the
/// kind differs. A put would hand Bob the right to sell 5 NVDAx for 900 USDC,
/// not to buy them. Bob's purchase is refused with `OptionTermsChanged`, and
/// no USDC moves: Alice's 900 USDC of put collateral stays in the vault.
#[test]
fn test_buy_option_refuses_a_call_switched_to_a_put() {
    let mut venue = Venue::new();
    let alice = venue.person(FIVE_NVDAX, STANDARD_USDC);
    let bob = venue.person(0, STANDARD_USDC);
    let option = venue.write_call(&alice);
    let seen = venue.listed_terms(&option);
    assert_eq!(seen.kind, OptionKind::Call);

    venue.cancel_option(&alice, &option).unwrap();
    let switched = OptionTerms {
        kind: OptionKind::Put,
        ..seen
    };
    let rewritten = venue.write_option(&alice, 1, switched).unwrap();
    assert_eq!(rewritten, option);
    assert_eq!(venue.option_state(&option).kind, OptionKind::Put);

    assert_fails_with(
        venue.buy_option_with_terms(&bob, &alice.pubkey(), &option, seen),
        OptionsError::OptionTermsChanged,
    );
    assert_eq!(venue.balance(&bob.quote), STANDARD_USDC);
    assert_eq!(
        venue.balance(&alice.quote),
        STANDARD_USDC - CALL_STRIKE_AMOUNT
    );
    assert_eq!(venue.balance(&alice.underlying), FIVE_NVDAX);
    assert_eq!(venue.balance(&venue.quote_vault), CALL_STRIKE_AMOUNT);
    assert_eq!(venue.balance(&venue.underlying_vault), 0);
    let state = venue.option_state(&option);
    assert_eq!(state.status, OptionStatus::Listed);
    assert_eq!(state.holder, Address::default());
    assert_eq!(venue.market_state().fees_owed, 0);
    venue.assert_vaults_match_ledger();
}

/// A purchase whose terms match the option's goes through: Bob, reading the
/// rewritten option at a 50 USDC premium, buys it at that premium, paying
/// 0.50 USDC to the venue and 49.50 USDC to Alice.
#[test]
fn test_buy_option_succeeds_when_the_terms_match() {
    let mut venue = Venue::new();
    let alice = venue.person(FIVE_NVDAX, STANDARD_USDC);
    let bob = venue.person(0, STANDARD_USDC);
    let option = venue.write_call(&alice);
    let first = venue.listed_terms(&option);
    venue.cancel_option(&alice, &option).unwrap();
    let premium = 2 * CALL_PREMIUM;
    venue
        .write_option(&alice, 1, OptionTerms { premium, ..first })
        .unwrap();
    let seen = venue.listed_terms(&option);
    assert_eq!(seen.premium, premium);

    venue
        .buy_option_with_terms(&bob, &alice.pubkey(), &option, seen)
        .unwrap();

    let fee = 500_000; // 0.50 USDC
    assert_eq!(venue.balance(&bob.quote), STANDARD_USDC - premium);
    assert_eq!(venue.balance(&alice.quote), STANDARD_USDC + premium - fee);
    assert_eq!(venue.balance(&venue.quote_vault), fee);
    let state = venue.option_state(&option);
    assert_eq!(state.holder, bob.pubkey());
    assert_eq!(state.status, OptionStatus::Held);
    assert_eq!(venue.market_state().fees_owed, fee);
    venue.assert_vaults_match_ledger();
}

/// A writer cannot buy their own option. `buyer_quote` and `writer_quote`
/// are each bound to their party's associated token account, so with Alice
/// on both sides they are one account in two mutable slots. Loading the
/// second slot takes a second exclusive borrow of the account's data, which
/// fails with `AccountBorrowFailed` before any handler code runs. The option stays listed and no USDC moves.
#[test]
fn test_writer_cannot_buy_their_own_option() {
    let mut venue = Venue::new();
    let alice = venue.person(FIVE_NVDAX, STANDARD_USDC);
    let option = venue.write_call(&alice);

    let error = venue
        .buy_option(&alice, &alice.pubkey(), &option)
        .expect_err("a writer buying their own option should fail");
    assert!(
        error.contains("AccountBorrowFailed"),
        "expected AccountBorrowFailed, got: {error}"
    );
    assert_eq!(venue.option_state(&option).status, OptionStatus::Listed);
    assert_eq!(venue.balance(&alice.quote), STANDARD_USDC);
    assert_eq!(venue.market_state().fees_owed, 0);
}

/// Only the holder can exercise: an unsold option has no holder, and a stranger
/// is not the holder of a sold one. Both refusals are the `holder` account's
/// `address = option.holder` constraint.
#[test]
fn test_exercise_is_refused_for_anyone_but_the_holder() {
    let mut venue = Venue::new();
    let alice = venue.person(FIVE_NVDAX, STANDARD_USDC);
    let bob = venue.person(0, STANDARD_USDC);
    let mallory = venue.person(0, STANDARD_USDC);
    let option = venue.write_call(&alice);

    assert_fails_with_anchor_error(
        venue.exercise_option(&mallory, &alice.pubkey(), &option),
        AnchorErrorCode::ConstraintAddress,
    );
    venue.buy_option(&bob, &alice.pubkey(), &option).unwrap();
    // A fresh blockhash, or Mallory's identical retry would be dropped as a
    // duplicate instead of reaching the constraint.
    venue.svm.expire_blockhash();
    assert_fails_with_anchor_error(
        venue.exercise_option(&mallory, &alice.pubkey(), &option),
        AnchorErrorCode::ConstraintAddress,
    );
    assert_eq!(venue.balance(&venue.underlying_vault), FIVE_NVDAX);
}

/// A sold, unexercised, unexpired option has no proceeds to collect, and after
/// exercise only the writer may collect them.
#[test]
fn test_collect_proceeds_needs_an_exercised_option_and_the_writer() {
    let mut venue = Venue::new();
    let alice = venue.person(FIVE_NVDAX, STANDARD_USDC);
    let bob = venue.person(0, STANDARD_USDC);
    let mallory = venue.person(0, STANDARD_USDC);
    let option = venue.write_call(&alice);
    venue.buy_option(&bob, &alice.pubkey(), &option).unwrap();

    assert_fails_with(
        venue.collect_proceeds(&alice, &option),
        OptionsError::OptionNotExercised,
    );

    venue
        .exercise_option(&bob, &alice.pubkey(), &option)
        .unwrap();
    assert_fails_with_anchor_error(
        venue.collect_proceeds(&mallory, &option),
        AnchorErrorCode::ConstraintAddress,
    );
    assert_fails_with_anchor_error(
        venue.collect_proceeds(&bob, &option),
        AnchorErrorCode::ConstraintAddress,
    );
    assert_eq!(venue.balance(&venue.quote_vault), 900 * ONE_USDC + 250_000);
}

/// An exercised option has no collateral left to reclaim, whatever the clock
/// says: the holder took it.
#[test]
fn test_reclaim_is_refused_after_exercise() {
    let mut venue = Venue::new();
    let alice = venue.person(FIVE_NVDAX, STANDARD_USDC);
    let bob = venue.person(0, STANDARD_USDC);
    let option = venue.write_call(&alice);
    venue.buy_option(&bob, &alice.pubkey(), &option).unwrap();
    venue
        .exercise_option(&bob, &alice.pubkey(), &option)
        .unwrap();
    let expiry = venue.option_state(&option).expiry;

    venue.warp_to(expiry + 1);
    assert_fails_with(
        venue.reclaim_collateral(&alice, &option),
        OptionsError::OptionNotHeld,
    );
}

#[test]
fn test_collect_fees_is_refused_for_anyone_but_the_admin() {
    let mut venue = Venue::new();
    let alice = venue.person(FIVE_NVDAX, STANDARD_USDC);
    let bob = venue.person(0, STANDARD_USDC);
    let mallory = venue.person(0, STANDARD_USDC);
    let option = venue.write_call(&alice);
    venue.buy_option(&bob, &alice.pubkey(), &option).unwrap();

    assert_fails_with_anchor_error(
        venue.collect_fees_as(&mallory.keypair),
        AnchorErrorCode::ConstraintAddress,
    );
    assert_eq!(venue.market_state().fees_owed, 250_000);
}

// ===========================================================================
// Parameter validation
// ===========================================================================

#[test]
fn test_write_option_rejects_zero_amounts_and_a_free_premium() {
    let mut venue = Venue::new();
    let alice = venue.person(FIVE_NVDAX, STANDARD_USDC);
    let expiry = venue.now() + ONE_WEEK;

    let attempts = [
        (0, CALL_STRIKE_AMOUNT, CALL_PREMIUM),
        (CALL_UNDERLYING, 0, CALL_PREMIUM),
        (CALL_UNDERLYING, CALL_STRIKE_AMOUNT, 0),
    ];
    for (id, (underlying_amount, strike_amount, premium)) in attempts.into_iter().enumerate() {
        let terms = OptionTerms {
            kind: OptionKind::Call,
            underlying_amount,
            strike_amount,
            premium,
            expiry,
        };
        assert_fails_with(
            venue.write_option(&alice, id as u64 + 10, terms),
            OptionsError::InvalidParameter,
        );
    }
    assert_eq!(venue.balance(&alice.underlying), FIVE_NVDAX);
}

/// The holder may exercise while now < expiry, so an expiry at or before now
/// would be an option nobody could ever exercise.
#[test]
fn test_write_option_rejects_an_expiry_that_has_passed() {
    let mut venue = Venue::new();
    let alice = venue.person(FIVE_NVDAX, STANDARD_USDC);
    let now = venue.now();

    for expiry in [now, now - SECONDS_PER_DAY] {
        assert_fails_with(
            venue.write_option(&alice, 20, call_terms(expiry)),
            OptionsError::ExpiryInPast,
        );
    }
}

#[test]
fn test_initialize_market_rejects_a_full_fee() {
    assert_fails_with(
        Venue::try_new(10_000, false),
        OptionsError::InvalidParameter,
    );
}

#[test]
fn test_initialize_market_rejects_the_same_mint_on_both_sides() {
    assert_fails_with(
        Venue::try_new(FEE_BPS, true),
        OptionsError::InvalidParameter,
    );
}

// ===========================================================================
// Anyone can create a market
// ===========================================================================

/// Maria and Mallory each open a market for NVDAx/USDC with the same number.
/// Mallory goes first and sets a 99.99% fee. The admin's address is part of a
/// market's address, so Mallory's market is at a different address from the
/// one Maria's writers and buyers expect, and Maria's market still opens
/// there with her as admin and her fee.
#[test]
fn test_two_wallets_each_create_a_market_for_the_same_pair() {
    let mut venue = Venue::new();
    let maria = venue.admin.insecure_clone();
    let mallory = create_wallet(&mut venue.svm, 100_000_000_000).unwrap();
    let market_id = MARKET_ID + 1;

    let mallorys_market = venue
        .create_market(&mallory, market_id, 9_999)
        .expect("Mallory opens her own market");
    let marias_market = venue
        .create_market(&maria, market_id, FEE_BPS)
        .expect("Maria opens her market after Mallory opened hers");

    assert_ne!(marias_market, mallorys_market);
    assert_eq!(
        marias_market,
        market_address(
            &venue.underlying_mint,
            &venue.quote_mint,
            &maria.pubkey(),
            market_id
        )
    );
    let marias_state = venue.market_state_at(&marias_market);
    assert_eq!(marias_state.admin, maria.pubkey());
    assert_eq!(marias_state.market_id, market_id);
    assert_eq!(marias_state.fee_bps, FEE_BPS);
    let mallorys_state = venue.market_state_at(&mallorys_market);
    assert_eq!(mallorys_state.admin, mallory.pubkey());
    assert_eq!(mallorys_state.market_id, market_id);
    assert_eq!(mallorys_state.fee_bps, 9_999);
}

/// Mallory cannot open a market at the address of Maria's. She signs
/// `initialize_market` as admin but passes the address Maria's market would
/// have. The program derives the market's address from the signer, so the
/// address does not match and the instruction is refused.
#[test]
fn test_a_market_cannot_be_created_at_another_wallets_address() {
    let mut venue = Venue::new();
    let maria = venue.admin.insecure_clone();
    let mallory = create_wallet(&mut venue.svm, 100_000_000_000).unwrap();
    let market_id = MARKET_ID + 1;

    let (_, marias_addresses) = initialize_market_instruction(
        &maria.pubkey(),
        &venue.underlying_mint,
        &venue.quote_mint,
        market_id,
        FEE_BPS,
        token_program_id(),
    );
    let instruction = Instruction::new_with_bytes(
        options::id(),
        &options::instruction::InitializeMarket {
            market_id,
            fee_bps: 9_999,
        }
        .data(),
        options::accounts::InitializeMarketAccountConstraints {
            admin: mallory.pubkey(),
            market: marias_addresses.market,
            underlying_mint: venue.underlying_mint,
            quote_mint: venue.quote_mint,
            underlying_vault: marias_addresses.underlying_vault,
            quote_vault: marias_addresses.quote_vault,
            token_program: token_program_id(),
            system_program: system_program::ID,
        }
        .to_account_metas(None),
    );

    // Anchor reports a seeds mismatch as the built-in `InvalidSeeds` error.
    let error = venue
        .send(instruction, &mallory)
        .expect_err("a market at another wallet's address should be refused");
    assert!(
        error.contains("InvalidSeeds"),
        "expected InvalidSeeds, got: {error}"
    );
    assert!(
        venue.svm.get_account(&marias_addresses.market).is_none(),
        "Mallory created a market at Maria's address"
    );

    venue
        .create_market(&maria, market_id, FEE_BPS)
        .expect("Maria opens her market");
    assert_eq!(
        venue.market_state_at(&marias_addresses.market).admin,
        maria.pubkey()
    );
}

/// The number is part of the market's address too, so Maria can run a second
/// market for the same pair, here one with a zero fee, beside her first.
#[test]
fn test_one_wallet_creates_a_second_market_for_the_same_pair() {
    let mut venue = Venue::new();
    let maria = venue.admin.insecure_clone();

    let second_market = venue
        .create_market(&maria, MARKET_ID + 1, 0)
        .expect("Maria opens a second market");

    assert_ne!(second_market, venue.market);
    let first_state = venue.market_state();
    assert_eq!(first_state.market_id, MARKET_ID);
    assert_eq!(first_state.fee_bps, FEE_BPS);
    let second_state = venue.market_state_at(&second_market);
    assert_eq!(second_state.admin, maria.pubkey());
    assert_eq!(second_state.market_id, MARKET_ID + 1);
    assert_eq!(second_state.fee_bps, 0);
    assert_ne!(second_state.quote_vault, first_state.quote_vault);
    assert_ne!(second_state.underlying_vault, first_state.underlying_vault);
}

/// A market can be created once. Maria's second `initialize_market` with the
/// same tokens and the same number names an account that already exists, so
/// the System Program refuses to create it, and the fee she set first stays.
#[test]
fn test_creating_the_same_market_twice_is_refused() {
    let mut venue = Venue::new();
    let maria = venue.admin.insecure_clone();

    // A fresh blockhash, so the second transaction is not dropped as a
    // duplicate of the one that created the market.
    venue.svm.expire_blockhash();
    assert_fails_with_code(
        venue.create_market(&maria, MARKET_ID, 9_999),
        ACCOUNT_ALREADY_IN_USE,
    );
    assert_eq!(venue.market_state().fee_bps, FEE_BPS);
}

/// Opening her own market for the pair gives Mallory no power over Maria's.
/// Bob pays a premium on Maria's market, which leaves 0.25 USDC of fees
/// there. Mallory, admin of her own market, tries to sweep them and is
/// refused, because she is not the admin recorded in Maria's market.
#[test]
fn test_admin_of_one_market_cannot_collect_the_fees_of_another() {
    let mut venue = Venue::new();
    let alice = venue.person(FIVE_NVDAX, STANDARD_USDC);
    let bob = venue.person(0, STANDARD_USDC);
    let mallory = venue.person(0, STANDARD_USDC);
    venue
        .create_market(&mallory.keypair, MARKET_ID, FEE_BPS)
        .expect("Mallory opens her own market");
    let option = venue.write_call(&alice);
    venue.buy_option(&bob, &alice.pubkey(), &option).unwrap();

    assert_fails_with_anchor_error(
        venue.collect_fees_as(&mallory.keypair),
        AnchorErrorCode::ConstraintAddress,
    );
    assert_eq!(venue.market_state().fees_owed, 250_000);
    assert_eq!(venue.balance(&mallory.quote), STANDARD_USDC);
}

/// The Token Extensions Program.
fn token_extensions_program_id() -> Address {
    "TokenzQdBNbLqP5VEhdkAS6EPFLC1PHnBqCXEpPxuEb"
        .parse()
        .unwrap()
}

/// Writes a token made with the Token Extensions Program into the test
/// validator and returns its address. With `transfer_fee_basis_points` set,
/// the token has the transfer fee extension charging that fee; with `None` it
/// has no extensions.
///
/// The account is laid out as the token program stores it: the 82-byte base
/// (mint authority, supply, decimals, initialized flag, no freeze authority),
/// padding up to 165 bytes, one account-type byte (1 = mint), then the
/// extension as a 2-byte type (1 = transfer fee config), a 2-byte length (108)
/// and the config: two empty authorities, the withheld amount, and the older
/// and newer fee, each an epoch, a maximum fee and the fee in basis points.
fn add_token_extensions_mint(
    svm: &mut LiteSVM,
    funded_account: &Address,
    mint_authority: &Address,
    decimals: u8,
    transfer_fee_basis_points: Option<u16>,
) -> Address {
    let mut data = Vec::new();
    data.extend_from_slice(&1u32.to_le_bytes());
    data.extend_from_slice(mint_authority.as_ref());
    data.extend_from_slice(&0u64.to_le_bytes());
    data.push(decimals);
    data.push(1);
    data.extend_from_slice(&[0u8; 36]);
    if let Some(basis_points) = transfer_fee_basis_points {
        data.resize(165, 0);
        data.push(1);
        data.extend_from_slice(&1u16.to_le_bytes());
        data.extend_from_slice(&108u16.to_le_bytes());
        data.extend_from_slice(&[0u8; 72]);
        for _ in 0..2 {
            data.extend_from_slice(&0u64.to_le_bytes());
            data.extend_from_slice(&u64::MAX.to_le_bytes());
            data.extend_from_slice(&basis_points.to_le_bytes());
        }
    }
    let mint = Keypair::new().pubkey();
    write_token_extensions_account(svm, funded_account, mint, data);
    mint
}

/// Stores `data` at `address` as an account the Token Extensions Program
/// owns. `funded_account` is any existing wallet: its account is copied so
/// the new one starts with enough SOL to be rent exempt.
fn write_token_extensions_account(
    svm: &mut LiteSVM,
    funded_account: &Address,
    address: Address,
    data: Vec<u8>,
) {
    let mut account = svm
        .get_account(funded_account)
        .expect("funded account exists");
    account.data = data;
    account.owner = token_extensions_program_id();
    account.executable = false;
    svm.set_account(address, account).unwrap();
}

/// Tries to open a market for two Token Extensions tokens, the underlying of
/// which charges `transfer_fee_basis_points` on every transfer when that is
/// set. Returns the test validator, the market's address and the result of
/// `initialize_market`.
fn initialize_market_with_token_extensions_tokens(
    transfer_fee_basis_points: Option<u16>,
) -> (LiteSVM, Address, Result<(), String>) {
    let mut svm = anchor_v2_testing::svm();
    svm.add_program(
        options::id(),
        include_bytes!("../../../target/deploy/options.so"),
    )
    .unwrap();

    let admin = create_wallet(&mut svm, 100_000_000_000).unwrap();
    let underlying_mint = add_token_extensions_mint(
        &mut svm,
        &admin.pubkey(),
        &admin.pubkey(),
        NVDAX_DECIMALS,
        transfer_fee_basis_points,
    );
    let quote_mint = add_token_extensions_mint(
        &mut svm,
        &admin.pubkey(),
        &admin.pubkey(),
        USDC_DECIMALS,
        None,
    );

    // One token program serves both vaults, so both tokens are Token
    // Extensions tokens.
    let (initialize_market, MarketAddresses { market, .. }) = initialize_market_instruction(
        &admin.pubkey(),
        &underlying_mint,
        &quote_mint,
        MARKET_ID,
        FEE_BPS,
        token_extensions_program_id(),
    );
    let result = send_transaction_from_instructions(
        &mut svm,
        vec![initialize_market],
        &[&admin],
        &admin.pubkey(),
        None,
    )
    .map(|_| ())
    .map_err(|error| format!("{error:?}"));
    (svm, market, result)
}

/// A token with the transfer fee extension keeps part of every transfer, so a
/// vault would receive less than the market records. With a 1% fee on the
/// underlying, a writer posting 5 NVDAx (500,000,000 minor units) as the
/// collateral of a call would put 495,000,000 in the vault while the market
/// records 500,000,000 owed, and the holder who exercised could not be paid
/// in full. The market refuses the token when it is opened.
#[test]
fn test_initialize_market_refuses_a_token_with_a_transfer_fee() {
    let (svm, market, result) = initialize_market_with_token_extensions_tokens(Some(100));
    assert_fails_with(result, OptionsError::TransferFeeNotSupported);
    assert!(svm.get_account(&market).is_none(), "the market was created");
}

/// A Token Extensions token without the transfer fee extension is accepted:
/// the vaults receive what is sent to them.
#[test]
fn test_initialize_market_accepts_a_token_extensions_token_without_a_transfer_fee() {
    let (svm, market, result) = initialize_market_with_token_extensions_tokens(None);
    result.expect("a market opens for Token Extensions tokens with no transfer fee");
    assert!(svm.get_account(&market).is_some(), "the market exists");
}

/// A venue run at cost is a valid choice: with a zero fee the writer
/// receives the whole premium in one transfer, and `buy_option` makes no
/// fee transfer at all rather than one for zero.
#[test]
fn test_zero_fee_venue_pays_the_writer_the_whole_premium() {
    let mut venue = Venue::try_new(0, false).unwrap();
    let alice = venue.person(FIVE_NVDAX, STANDARD_USDC);
    let bob = venue.person(0, STANDARD_USDC);
    let option = venue.write_call(&alice);

    let purchase = venue.buy_option(&bob, &alice.pubkey(), &option).unwrap();

    // The transfer to Alice, and nothing to the vault.
    assert_eq!(cpi_count(&purchase), 1);
    assert_eq!(venue.balance(&alice.quote), STANDARD_USDC + CALL_PREMIUM);
    assert_eq!(venue.market_state().fees_owed, 0);
    venue.assert_vaults_match_ledger();
}
