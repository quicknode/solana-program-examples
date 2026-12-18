pub use crate::errors::GameErrorCode;
pub use crate::state::game_data::GameData;
use crate::{state::player_data::PlayerData, NftAuthority};
use anchor_lang::prelude::*;
use anchor_lang::solana_program::program::invoke_signed;
use anchor_spl::token_2022_extensions::spl_token_metadata_interface;
use anchor_spl::token_interface::{spl_token_2022, Token2022, TokenAccount};
use session_keys::{Session, SessionToken};

pub fn chop_tree(
    context: Context<ChopTreeAccountConstraints>,
    counter: u16,
    amount: u64,
) -> Result<()> {
    // Save game_data bump on first creation (init_if_needed). See init_player.rs
    // for the same pattern.
    let game_data_bump = context.bumps.game_data;
    let account: &mut ChopTreeAccountConstraints<'_> = context.accounts;

    // The wood count is written into the NFT's metadata, and the program's
    // `nft_authority` account can write to every NFT this program has minted.
    // Only write to the one the player holds.
    require!(
        account.token_account.mint == account.mint.key()
            && account.token_account.owner == account.player.authority
            && account.token_account.amount == 1,
        GameErrorCode::PlayerDoesNotHoldNft
    );

    account.player.update_energy()?;
    account.player.print()?;

    if account.player.energy < amount {
        return err!(GameErrorCode::NotEnoughEnergy);
    }

    account.player.last_id = counter;
    account.player.chop_tree(amount)?;
    account.game_data.on_tree_chopped(amount)?;
    if account.game_data.bump == 0 {
        account.game_data.bump = game_data_bump;
    }

    msg!(
        "You chopped a tree and got 1 wood. You have {} wood and {} energy left.",
        context.accounts.player.wood,
        context.accounts.player.energy
    );

    // We use a PDA as a mint authority for the metadata account because we want to be able to update the NFT from
    // the program.
    let seeds = b"nft_authority";
    let bump = context.bumps.nft_authority;
    let signer: &[&[&[u8]]] = &[&[seeds, &[bump]]];

    // Update the metadata account with an additional metadata field in this case the player level
    invoke_signed(
        &spl_token_metadata_interface::instruction::update_field(
            &spl_token_2022::id(),
            context.accounts.mint.to_account_info().key,
            context.accounts.nft_authority.to_account_info().key,
            spl_token_metadata_interface::state::Field::Key("wood".to_string()),
            context.accounts.player.wood.to_string(),
        ),
        &[
            context.accounts.mint.to_account_info().clone(),
            context.accounts.nft_authority.to_account_info().clone(),
        ],
        signer,
    )?;

    Ok(())
}

#[derive(Accounts, Session)]
#[instruction(level_seed: String)]
pub struct ChopTreeAccountConstraints<'info> {
    #[session(
        // The ephemeral key pair signing the transaction
        signer = signer,
        // The authority of the user account which must have created the session
        authority = player.authority.key()
    )]
    // Session Tokens are passed as optional accounts
    pub session_token: Option<Account<'info, SessionToken>>,

    // There is one PlayerData account
    #[account(
        mut,
        seeds = [b"player".as_ref(), player.authority.key().as_ref()],
        bump = player.bump,
    )]
    pub player: Account<'info, PlayerData>,

    // There can be multiple levels the seed for the level is passed in the instruction
    // First player starting a new level will pay for the account in the current setup
    #[account(
        init_if_needed,
        payer = signer,
        space = GameData::DISCRIMINATOR.len() + GameData::INIT_SPACE,
        seeds = [b"game_data".as_ref(), level_seed.as_bytes()],
        bump,
    )]
    pub game_data: Account<'info, GameData>,

    #[account(mut)]
    pub signer: Signer<'info>,
    pub system_program: Program<'info, System>,
    /// CHECK: the handler requires `token_account` to hold this mint's NFT
    #[account(mut)]
    pub mint: UncheckedAccount<'info>,
    /// The player's token account for `mint`. It must hold the NFT.
    pub token_account: InterfaceAccount<'info, TokenAccount>,
    #[account(
        init_if_needed,
        seeds = [b"nft_authority".as_ref()],
        bump,
        space = NftAuthority::DISCRIMINATOR.len() + NftAuthority::INIT_SPACE,
        payer = signer,
    )]
    pub nft_authority: Account<'info, NftAuthority>,
    pub token_program: Program<'info, Token2022>,
}
