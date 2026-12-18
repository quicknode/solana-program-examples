use crate::state::*;

/// Verify state helpers round-trip correctly.
#[test]
fn test_ab_wallet_state() {
    let addr = quasar_lang::prelude::Address::new_from_array([42u8; 32]);
    let mut buf = [0u8; AB_WALLET_SIZE as usize];

    write_ab_wallet(&mut buf, &addr, true);
    assert!(read_wallet_allowed(&buf));
    assert_eq!(read_wallet_address(&buf), &[42u8; 32]);

    write_ab_wallet(&mut buf, &addr, false);
    assert!(!read_wallet_allowed(&buf));
}

#[test]
fn test_config_state() {
    let addr = quasar_lang::prelude::Address::new_from_array([7u8; 32]);
    let mut buf = [0u8; CONFIG_SIZE as usize];

    write_config(&mut buf, &addr, 255);
    assert_eq!(read_config_authority(&buf), &[7u8; 32]);
    assert_eq!(read_config_bump(&buf), 255);
}

#[test]
fn test_mode_conversions() {
    assert_eq!(mode_to_metadata_value(0), MODE_ALLOW);
    assert_eq!(mode_to_metadata_value(1), MODE_BLOCK);
    assert_eq!(mode_to_metadata_value(2), MODE_MIXED);
    assert_eq!(mode_to_metadata_value(99), MODE_ALLOW); // default

    assert_eq!(metadata_value_to_mode(MODE_ALLOW), 0);
    assert_eq!(metadata_value_to_mode(MODE_BLOCK), 1);
    assert_eq!(metadata_value_to_mode(MODE_MIXED), 2);
    assert_eq!(metadata_value_to_mode(b"Unknown"), 0); // default
}

/// Tests that send `init_config` to the built program.
mod init_config {
    use {
        crate::{cpi::InitConfigInstruction, state::read_config_authority},
        quasar_test::prelude::*,
    };

    // Deterministic addresses keep tests independent of discovery order.
    const MARIA: Pubkey = Pubkey::new_from_array([1; 32]);
    const MALLORY: Pubkey = Pubkey::new_from_array([2; 32]);

    /// The loader that owns every upgradeable program and its `ProgramData`
    /// account.
    const UPGRADEABLE_LOADER_ID: Pubkey =
        Pubkey::from_str_const("BPFLoaderUpgradeab1e11111111111111111111111");

    fn config_address() -> Pubkey {
        let program_id: Pubkey = crate::ID.into();
        Pubkey::find_program_address(&[b"config"], &program_id).0
    }

    /// The `ProgramData` account the loader keeps for this program.
    fn program_data_address() -> Pubkey {
        let program_id: Pubkey = crate::ID.into();
        Pubkey::find_program_address(&[program_id.as_ref()], &UPGRADEABLE_LOADER_ID).0
    }

    /// Install this program's `ProgramData` account naming
    /// `upgrade_authority`, as a real deploy by that wallet would. The layout
    /// is a 4-byte tag, an 8-byte slot, a 1-byte "has authority" flag, then
    /// the authority's address.
    fn add_program_data(test: &mut Test, upgrade_authority: Pubkey) {
        let mut data = vec![3, 0, 0, 0];
        data.extend_from_slice(&0u64.to_le_bytes());
        data.push(1);
        data.extend_from_slice(upgrade_authority.as_ref());
        test.set_account(Account::new(
            program_data_address(),
            UPGRADEABLE_LOADER_ID,
            1_000_000_000,
            data,
        ));
    }

    /// Maria deployed the program, so she is its upgrade authority. Before
    /// she has created the config, Mallory calls `init_config`. The config's
    /// authority decides which wallets are allowed or blocked for every token
    /// that uses this program, so if the first caller became the authority
    /// Mallory would control them all. Only the upgrade authority may create
    /// the config.
    #[quasar_test]
    fn init_config_refuses_a_caller_that_is_not_the_upgrade_authority(test: &mut Test) {
        test.add(Wallet::new().at(MARIA));
        test.add(Wallet::new().at(MALLORY));
        add_program_data(test, MARIA);

        test.send(InitConfigInstruction {
            payer: MALLORY,
            config: config_address(),
            program_data: program_data_address(),
        })
        .fails(ProgramError::IncorrectAuthority);
        assert!(
            test.account(config_address()).is_none(),
            "Mallory created the config"
        );

        // Maria creates the config and is recorded as the authority.
        test.send(InitConfigInstruction {
            payer: MARIA,
            config: config_address(),
            program_data: program_data_address(),
        })
        .succeeds();
        let config = test.account(config_address()).expect("config exists");
        assert_eq!(read_config_authority(&config.data), MARIA.as_ref());
    }
}

/// Tests that send `remove_wallet` to the built program.
mod remove_wallet {
    use {
        crate::cpi::{InitWalletInstruction, RemoveWalletInstruction},
        quasar_test::prelude::*,
    };

    // Deterministic addresses keep tests independent of discovery order.
    const MARIA: Pubkey = Pubkey::new_from_array([1; 32]);
    const ALICE: Pubkey = Pubkey::new_from_array([3; 32]);
    const MINT: Pubkey = Pubkey::new_from_array([4; 32]);

    fn program_id() -> Pubkey {
        crate::ID.into()
    }

    fn config_address() -> Pubkey {
        Pubkey::find_program_address(&[b"config"], &program_id()).0
    }

    fn wallet_entry_address(wallet: Pubkey) -> Pubkey {
        Pubkey::find_program_address(&[b"ab_wallet", wallet.as_ref()], &program_id()).0
    }

    /// Install the config with Maria as the list authority. The layout is the
    /// authority's address followed by the bump.
    fn add_config(test: &mut Test) {
        let (config, bump) = Pubkey::find_program_address(&[b"config"], &program_id());
        let mut data = MARIA.as_ref().to_vec();
        data.push(bump);
        test.set_account(Account::new(config, program_id(), 1_000_000_000, data));
    }

    /// `remove_wallet` closes a wallet entry and sends its SOL to the list
    /// authority. The program's accounts carry no type tag, so the handler
    /// has to check that the account it closes is a wallet entry. Here Maria,
    /// the list authority, passes the ExtraAccountMetaList of a token that
    /// uses this hook. Closing it would break that token's transfers, and the
    /// token's issuer never agreed to that. The handler must refuse.
    #[quasar_test]
    fn remove_wallet_refuses_an_account_that_is_not_a_wallet_entry(test: &mut Test) {
        test.add(Wallet::new().at(MARIA));
        add_config(test);

        let meta_list =
            Pubkey::find_program_address(&[b"extra-account-metas", MINT.as_ref()], &program_id()).0;
        let meta_list_data = vec![7u8; 51];
        test.set_account(Account::new(
            meta_list,
            program_id(),
            1_000_000_000,
            meta_list_data.clone(),
        ));

        test.send(RemoveWalletInstruction {
            authority: MARIA,
            config: config_address(),
            ab_wallet: meta_list,
        })
        .fails(ProgramError::InvalidAccountData);

        let after = test.account(meta_list).expect("the list still exists");
        assert_eq!(after.lamports, 1_000_000_000);
        assert_eq!(after.data, meta_list_data);
    }

    /// A real wallet entry is still removed, and its SOL goes to Maria.
    #[quasar_test]
    fn remove_wallet_closes_a_wallet_entry(test: &mut Test) {
        test.add(Wallet::new().at(MARIA));
        test.add(Wallet::new().at(ALICE));
        add_config(test);
        let entry = wallet_entry_address(ALICE);

        test.send(InitWalletInstruction {
            authority: MARIA,
            config: config_address(),
            wallet: ALICE,
            ab_wallet: entry,
            allowed: true,
        })
        .succeeds();
        assert!(test.account(entry).is_some());

        test.send(RemoveWalletInstruction {
            authority: MARIA,
            config: config_address(),
            ab_wallet: entry,
        })
        .succeeds();
        let closed = test.account(entry);
        assert!(
            closed.is_none() || closed.unwrap().lamports == 0,
            "the wallet entry still holds SOL"
        );
    }
}

/// Tests of the ExtraAccountMetaList that `init_mint` and `attach_to_mint`
/// write for a mint.
mod extra_metas {
    use {
        crate::{
            constants::AB_WALLET_SEED,
            instructions::{write_ab_wallet_extra_metas, EXTRA_METAS_SIZE},
        },
        spl_discriminator::{ArrayDiscriminator, SplDiscriminate},
        spl_tlv_account_resolution::{
            account::ExtraAccountMeta, seeds::Seed, state::ExtraAccountMetaList,
        },
        spl_type_length_value::state::TlvStateBorrowed,
    };

    /// The instruction the Token Extensions program sends a transfer hook. Its
    /// discriminator is the type of the list's entry in the account.
    struct Execute;

    impl SplDiscriminate for Execute {
        const SPL_DISCRIMINATOR: ArrayDiscriminator =
            ArrayDiscriminator::new([105, 37, 101, 197, 75, 251, 102, 26]);
    }

    /// Read an ExtraAccountMetaList account with `spl-tlv-account-resolution`,
    /// the crate the Token Extensions program reads it with during a transfer.
    fn decode_extra_account_metas(data: &[u8]) -> Vec<ExtraAccountMeta> {
        assert_eq!(
            Execute::SPL_DISCRIMINATOR,
            ArrayDiscriminator::new_with_hash_input("spl-transfer-hook-interface:execute"),
        );
        let state = TlvStateBorrowed::unpack(data).expect("the account is not a list of entries");
        let metas = ExtraAccountMetaList::unpack_with_tlv_state::<Execute>(&state)
            .expect("the account holds no list for the transfer hook instruction")
            .to_vec();
        assert_eq!(
            data.len(),
            ExtraAccountMetaList::size_of(metas.len()).unwrap(),
            "the account is not the size of its list"
        );
        metas
    }

    /// During a transfer the Token Extensions program reads the mint's
    /// ExtraAccountMetaList to work out which ABWallet to pass the hook. The
    /// list must decode to the seeds the Anchor version of this program
    /// stores: "ab_wallet", then the 32 bytes at offset 32 of account 2,
    /// which is the owner of the destination token account.
    #[test]
    fn extra_account_meta_list_decodes_to_the_ab_wallet_seeds() {
        // Both instructions create the account at this size, then write it
        // with this function.
        let mut data = [0u8; EXTRA_METAS_SIZE];
        write_ab_wallet_extra_metas(&mut data);

        let metas = decode_extra_account_metas(&data);
        assert_eq!(metas.len(), 1);
        // 1: an account of this program, found from seeds.
        assert_eq!(metas[0].discriminator, 1);
        assert_eq!(
            Seed::unpack_address_config(&metas[0].address_config).unwrap(),
            vec![
                Seed::Literal {
                    bytes: AB_WALLET_SEED.to_vec()
                },
                Seed::AccountData {
                    account_index: 2,
                    data_index: 32,
                    length: 32
                },
            ]
        );
        assert!(!bool::from(metas[0].is_signer));
        assert!(!bool::from(metas[0].is_writable));
    }
}
