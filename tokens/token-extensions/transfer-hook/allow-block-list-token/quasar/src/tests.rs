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
