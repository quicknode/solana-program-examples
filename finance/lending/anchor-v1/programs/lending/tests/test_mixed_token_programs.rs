//! Liquidation across token programs. A market can list one reserve on the
//! classic Token program and another on Token Extensions (Token-2022), and a
//! borrower can post collateral in one and borrow from the other.
//! `liquidate_obligation` moves the repaid debt through the repay reserve's
//! token program and the seized collateral shares through the collateral
//! reserve's, so such a position can be liquidated like any other.

mod common;

use anchor_lang::{
    prelude::Pubkey,
    solana_program::instruction::{AccountMeta, Instruction},
    system_program, InstructionData, ToAccountMetas,
};
use lending::constants::{
    LIQUIDITY_VAULT_SEED, MINIMUM_SHARES, OBLIGATION_SEED, OBLIGATION_SHARE_VAULT_SEED,
    RESERVE_SEED, SHARE_MINT_SEED,
};
use solana_keypair::Keypair;
use solana_kite::send_transaction_from_instructions;
use solana_signer::Signer;

use common::{cents, default_config, dollars, Env};

const DECIMALS: u8 = 6;
const SUPPLIER_DEPOSIT: u64 = 1_000_000_000; // 1,000 of the debt asset
const COLLATERAL_POSTED: u64 = 1_000_000_000; // 1,000 collateral shares
const BORROWED: u64 = 700_000_000; // 700 of the debt asset
const LIQUIDATOR_FUNDS: u64 = 1_000_000_000;
const REPAY: u64 = 100_000_000; // 100 of the debt asset
/// 100 repaid at $1, plus the 5% bonus, in collateral worth $0.80 a share:
/// 105 / 0.8 = 131.25 shares.
const SEIZED: u64 = 131_250_000;

fn classic() -> Pubkey {
    anchor_spl::token::ID
}

fn token_2022() -> Pubkey {
    anchor_spl::token_2022::ID
}

fn pda(seeds: &[&[u8]]) -> Pubkey {
    Pubkey::find_program_address(seeds, &lending::id()).0
}

fn ata_program() -> Pubkey {
    "ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL"
        .parse()
        .unwrap()
}

/// The associated token account of `owner` for `mint` under `program`: the
/// token program is one of the seeds.
fn ata_on(owner: &Pubkey, mint: &Pubkey, program: &Pubkey) -> Pubkey {
    Pubkey::find_program_address(
        &[owner.as_ref(), program.as_ref(), mint.as_ref()],
        &ata_program(),
    )
    .0
}

fn send(
    env: &mut Env,
    instructions: Vec<Instruction>,
    signers: &[&Keypair],
    payer: &Pubkey,
) -> Result<(), String> {
    env.svm.expire_blockhash();
    send_transaction_from_instructions(&mut env.svm, instructions, signers, payer, None)
        .map_err(|thrown| format!("{thrown:?}"))
}

/// A mint on `program` with no extensions, the env owner as mint authority.
fn create_mint_on(env: &mut Env, program: &Pubkey) -> Pubkey {
    let owner = env.owner.insecure_clone();
    let mint = Keypair::new();
    let lamports = env.svm.minimum_balance_for_rent_exemption(82);
    // System Program CreateAccount: lamports, space, owning program.
    let mut create_data = 0u32.to_le_bytes().to_vec();
    create_data.extend_from_slice(&lamports.to_le_bytes());
    create_data.extend_from_slice(&82u64.to_le_bytes());
    create_data.extend_from_slice(program.as_ref());
    let create = Instruction {
        program_id: system_program::ID,
        accounts: vec![
            AccountMeta::new(owner.pubkey(), true),
            AccountMeta::new(mint.pubkey(), true),
        ],
        data: create_data,
    };
    // InitializeMint2: decimals, mint authority, no freeze authority.
    let mut data = vec![20u8, DECIMALS];
    data.extend_from_slice(owner.pubkey().as_ref());
    data.push(0);
    let initialize = Instruction {
        program_id: *program,
        accounts: vec![AccountMeta::new(mint.pubkey(), false)],
        data,
    };
    send(
        env,
        vec![create, initialize],
        &[&owner, &mint],
        &owner.pubkey(),
    )
    .unwrap();
    mint.pubkey()
}

fn create_ata_on(env: &mut Env, owner: &Keypair, mint: &Pubkey, program: &Pubkey) -> Pubkey {
    let address = ata_on(&owner.pubkey(), mint, program);
    if env.svm.get_account(&address).is_none() {
        let instruction = Instruction {
            program_id: ata_program(),
            accounts: vec![
                AccountMeta::new(owner.pubkey(), true),
                AccountMeta::new(address, false),
                AccountMeta::new_readonly(owner.pubkey(), false),
                AccountMeta::new_readonly(*mint, false),
                AccountMeta::new_readonly(system_program::ID, false),
                AccountMeta::new_readonly(*program, false),
            ],
            data: vec![],
        };
        send(env, vec![instruction], &[owner], &owner.pubkey()).unwrap();
    }
    address
}

fn mint_to_on(env: &mut Env, mint: &Pubkey, program: &Pubkey, destination: &Pubkey, amount: u64) {
    let owner = env.owner.insecure_clone();
    let mut data = vec![7u8]; // MintTo
    data.extend_from_slice(&amount.to_le_bytes());
    let instruction = Instruction {
        program_id: *program,
        accounts: vec![
            AccountMeta::new(*mint, false),
            AccountMeta::new(*destination, false),
            AccountMeta::new_readonly(owner.pubkey(), true),
        ],
        data,
    };
    send(env, vec![instruction], &[&owner], &owner.pubkey()).unwrap();
}

/// A token account's balance from the base layout, the same in both programs.
fn balance(env: &Env, account: &Pubkey) -> u64 {
    let data = env.svm.get_account(account).unwrap().data;
    u64::from_le_bytes(data[64..72].try_into().unwrap())
}

/// A reserve and the token program its mint, share mint and vaults are on.
#[derive(Clone, Copy)]
struct Reserve {
    mint: Pubkey,
    reserve: Pubkey,
    share_mint: Pubkey,
    liquidity_vault: Pubkey,
    price_feed: Pubkey,
    program: Pubkey,
}

fn refresh_reserve_instruction(reserve: &Reserve) -> Instruction {
    Instruction {
        program_id: lending::id(),
        accounts: lending::accounts::RefreshReserve {
            reserve: reserve.reserve,
        }
        .to_account_metas(None),
        data: lending::instruction::RefreshReserve {}.data(),
    }
}

fn refresh_obligation_instruction(
    obligation: Pubkey,
    deposits: &[&Reserve],
    borrows: &[&Reserve],
) -> Instruction {
    let mut accounts = lending::accounts::RefreshObligation { obligation }.to_account_metas(None);
    for reserve in deposits.iter().chain(borrows.iter()) {
        accounts.push(AccountMeta::new_readonly(reserve.reserve, false));
        accounts.push(AccountMeta::new_readonly(reserve.price_feed, false));
    }
    Instruction {
        program_id: lending::id(),
        accounts,
        data: lending::instruction::RefreshObligation {}.data(),
    }
}

fn supply(env: &mut Env, user: &Keypair, reserve: &Reserve, amount: u64) {
    let user_liquidity = create_ata_on(env, user, &reserve.mint, &reserve.program);
    mint_to_on(
        env,
        &reserve.mint,
        &reserve.program,
        &user_liquidity,
        amount,
    );
    let user_share = create_ata_on(env, user, &reserve.share_mint, &reserve.program);
    let deposit = Instruction {
        program_id: lending::id(),
        accounts: lending::accounts::DepositReserveLiquidity {
            reserve: reserve.reserve,
            liquidity_mint: reserve.mint,
            liquidity_vault: reserve.liquidity_vault,
            share_mint: reserve.share_mint,
            user_liquidity,
            user_share,
            owner: user.pubkey(),
            token_program: reserve.program,
        }
        .to_account_metas(None),
        data: lending::instruction::DepositReserveLiquidity {
            liquidity_amount: amount,
        }
        .data(),
    };
    send(
        env,
        vec![refresh_reserve_instruction(reserve), deposit],
        &[user],
        &user.pubkey(),
    )
    .unwrap();
}

/// The market owner lists a $1 asset minted on `program` and makes the
/// opening deposit.
fn add_reserve_on(env: &mut Env, program: Pubkey) -> Reserve {
    let mint = create_mint_on(env, &program);
    env.set_price(mint, dollars(1));
    let market = env.market;
    let reserve = pda(&[RESERVE_SEED, market.as_ref(), mint.as_ref()]);
    let handle = Reserve {
        mint,
        reserve,
        share_mint: pda(&[SHARE_MINT_SEED, reserve.as_ref()]),
        liquidity_vault: pda(&[LIQUIDITY_VAULT_SEED, reserve.as_ref()]),
        price_feed: env.price_feed_address(market, mint),
        program,
    };
    let owner = env.owner.insecure_clone();
    let instruction = Instruction {
        program_id: lending::id(),
        accounts: lending::accounts::InitializeReserve {
            lending_market: market,
            owner: owner.pubkey(),
            reserve,
            liquidity_mint: mint,
            liquidity_vault: handle.liquidity_vault,
            share_mint: handle.share_mint,
            price_feed: handle.price_feed,
            token_program: program,
            system_program: system_program::ID,
        }
        .to_account_metas(None),
        data: lending::instruction::InitializeReserve {
            config: default_config(),
        }
        .data(),
    };
    send(env, vec![instruction], &[&owner], &owner.pubkey()).unwrap();
    supply(env, &owner, &handle, MINIMUM_SHARES + 1);
    handle
}

/// A borrower who posted 1,000 collateral shares and borrowed 700 of the debt
/// asset, made unhealthy by the collateral falling to $0.80 ($640 of borrowing
/// power at the 80% threshold against $700 borrowed), and a liquidator who
/// holds 1,000 of the debt asset.
struct Position {
    env: Env,
    collateral: Reserve,
    debt: Reserve,
    obligation: Pubkey,
    vault: Pubkey,
    liquidator: Keypair,
    liquidator_repay_source: Pubkey,
    liquidator_collateral_destination: Pubkey,
}

fn unhealthy_position(collateral_program: Pubkey, debt_program: Pubkey) -> Position {
    let mut env = Env::new();
    let collateral = add_reserve_on(&mut env, collateral_program);
    let debt = add_reserve_on(&mut env, debt_program);

    let supplier = env.create_user();
    supply(&mut env, &supplier, &debt, SUPPLIER_DEPOSIT);

    let borrower = env.create_user();
    supply(&mut env, &borrower, &collateral, COLLATERAL_POSTED);
    let obligation = pda(&[
        OBLIGATION_SEED,
        env.market.as_ref(),
        borrower.pubkey().as_ref(),
    ]);
    let initialize = Instruction {
        program_id: lending::id(),
        accounts: lending::accounts::InitializeObligation {
            lending_market: env.market,
            obligation,
            owner: borrower.pubkey(),
            system_program: system_program::ID,
        }
        .to_account_metas(None),
        data: lending::instruction::InitializeObligation {}.data(),
    };
    send(&mut env, vec![initialize], &[&borrower], &borrower.pubkey()).unwrap();

    let vault = pda(&[
        OBLIGATION_SHARE_VAULT_SEED,
        collateral.reserve.as_ref(),
        obligation.as_ref(),
    ]);
    let post = Instruction {
        program_id: lending::id(),
        accounts: lending::accounts::DepositObligationCollateral {
            obligation,
            owner: borrower.pubkey(),
            reserve: collateral.reserve,
            share_mint: collateral.share_mint,
            obligation_share_vault: vault,
            user_share: ata_on(
                &borrower.pubkey(),
                &collateral.share_mint,
                &collateral.program,
            ),
            token_program: collateral.program,
            system_program: system_program::ID,
        }
        .to_account_metas(None),
        data: lending::instruction::DepositObligationCollateral {
            share_amount: COLLATERAL_POSTED,
        }
        .data(),
    };
    send(&mut env, vec![post], &[&borrower], &borrower.pubkey()).unwrap();

    let borrower_liquidity = create_ata_on(&mut env, &borrower, &debt.mint, &debt.program);
    let borrow = Instruction {
        program_id: lending::id(),
        accounts: lending::accounts::BorrowObligationLiquidity {
            obligation,
            owner: borrower.pubkey(),
            reserve: debt.reserve,
            price_feed: debt.price_feed,
            liquidity_mint: debt.mint,
            liquidity_vault: debt.liquidity_vault,
            user_liquidity: borrower_liquidity,
            token_program: debt.program,
        }
        .to_account_metas(None),
        data: lending::instruction::BorrowObligationLiquidity {
            liquidity_amount: BORROWED,
        }
        .data(),
    };
    send(
        &mut env,
        vec![
            refresh_reserve_instruction(&collateral),
            refresh_reserve_instruction(&debt),
            refresh_obligation_instruction(obligation, &[&collateral], &[]),
            borrow,
        ],
        &[&borrower],
        &borrower.pubkey(),
    )
    .unwrap();
    assert_eq!(balance(&env, &borrower_liquidity), BORROWED);

    env.set_price(collateral.mint, cents(80));

    let liquidator = env.create_user();
    let liquidator_repay_source = create_ata_on(&mut env, &liquidator, &debt.mint, &debt.program);
    mint_to_on(
        &mut env,
        &debt.mint,
        &debt.program,
        &liquidator_repay_source,
        LIQUIDATOR_FUNDS,
    );
    let liquidator_collateral_destination = create_ata_on(
        &mut env,
        &liquidator,
        &collateral.share_mint,
        &collateral.program,
    );

    Position {
        env,
        collateral,
        debt,
        obligation,
        vault,
        liquidator,
        liquidator_repay_source,
        liquidator_collateral_destination,
    }
}

impl Position {
    fn try_liquidate(
        &mut self,
        repay_token_program: Pubkey,
        collateral_token_program: Pubkey,
    ) -> Result<(), String> {
        let liquidate = Instruction {
            program_id: lending::id(),
            accounts: lending::accounts::LiquidateObligation {
                obligation: self.obligation,
                liquidator: self.liquidator.pubkey(),
                repay_reserve: self.debt.reserve,
                collateral_reserve: self.collateral.reserve,
                repay_price_feed: self.debt.price_feed,
                collateral_price_feed: self.collateral.price_feed,
                repay_liquidity_mint: self.debt.mint,
                collateral_share_mint: self.collateral.share_mint,
                repay_liquidity_vault: self.debt.liquidity_vault,
                obligation_collateral_vault: self.vault,
                liquidator_repay_source: self.liquidator_repay_source,
                liquidator_collateral_dest: self.liquidator_collateral_destination,
                repay_token_program,
                collateral_token_program,
            }
            .to_account_metas(None),
            data: lending::instruction::LiquidateObligation {
                liquidity_amount: REPAY,
            }
            .data(),
        };
        let liquidator = self.liquidator.insecure_clone();
        send(
            &mut self.env,
            vec![
                refresh_reserve_instruction(&self.collateral),
                refresh_reserve_instruction(&self.debt),
                refresh_obligation_instruction(self.obligation, &[&self.collateral], &[&self.debt]),
                liquidate,
            ],
            &[&liquidator],
            &liquidator.pubkey(),
        )
    }

    /// Liquidate with each reserve's own token program and check the repayment
    /// and the seizure.
    fn liquidates(mut self) {
        let (repay_program, collateral_program) = (self.debt.program, self.collateral.program);
        self.try_liquidate(repay_program, collateral_program)
            .unwrap();
        assert_eq!(
            LIQUIDATOR_FUNDS - balance(&self.env, &self.liquidator_repay_source),
            REPAY
        );
        assert_eq!(
            balance(&self.env, &self.liquidator_collateral_destination),
            SEIZED
        );
        assert_eq!(
            self.env.obligation(self.obligation).deposits[0].deposited_shares,
            COLLATERAL_POSTED - SEIZED
        );
    }
}

#[test]
fn liquidation_with_token_2022_collateral_and_classic_debt() {
    unhealthy_position(token_2022(), classic()).liquidates();
}

#[test]
fn liquidation_with_classic_collateral_and_token_2022_debt() {
    unhealthy_position(classic(), token_2022()).liquidates();
}

#[test]
fn liquidation_with_both_reserves_on_token_2022() {
    unhealthy_position(token_2022(), token_2022()).liquidates();
}

#[test]
fn liquidation_with_both_reserves_on_classic_token() {
    unhealthy_position(classic(), classic()).liquidates();
}

/// Each token program must be the one that owns its side's mint: a liquidator
/// cannot pass one program for both sides of a mixed position.
#[test]
fn liquidation_rejects_a_token_program_that_does_not_own_the_mint() {
    let mut position = unhealthy_position(token_2022(), classic());
    // Anchor's `mint::token_program` constraint checks each mint's owner.
    for (repay_program, collateral_program) in
        [(classic(), classic()), (token_2022(), token_2022())]
    {
        let error = position
            .try_liquidate(repay_program, collateral_program)
            .expect_err("a mismatched token program should be refused");
        assert!(error.contains("ConstraintMintTokenProgram"), "got: {error}");
    }
    // Nothing moved, and the right programs still liquidate.
    assert_eq!(
        balance(&position.env, &position.liquidator_repay_source),
        LIQUIDATOR_FUNDS
    );
    position.liquidates();
}
