# Changelog

## 2026-12-09

- `make_offer` creates the vault with `init_if_needed` instead of `init`. The vault is the offer PDA's associated token account, and the offer PDA comes from the maker and the `id`, so anyone could create a future offer's vault first; `init` then made every `make_offer` for that maker and `id` fail, permanently, because only this program can close the vault and it only does so when an offer is taken or cancelled. `test_make_offer_when_vault_already_exists` creates the vault first, then makes and takes the offer.

## Unreleased (2026-11-10)

- Tests run the three wrong-account attacks on `take_offer`, and each asserts that no token moves. `test_take_offer_rejects_taker_account_as_maker_token_account_b`: Bob names a second TSLAx account of his own as Alice's, refused by `associated_token::authority = maker` with `ConstraintTokenOwner` (2015); naming his associated token account there is already refused as a duplicate mutable account. `test_take_offer_rejects_vault_of_another_offer`: with two of Alice's offers open, Bob takes the first and names the second's vault, refused by `associated_token::authority = offer` with `ConstraintTokenOwner`. `test_take_offer_rejects_worthless_token_mint_b`: Bob pays in a mint he created, refused by `has_one = token_mint_b` with `ConstraintHasOne` (2001).

## Unreleased, 2026-10-05

- The tests tell the book's story the way the book does: token A is USDC, minted at 6 decimals, token B is TSLAx at 8, and Alice offers 250 USDC (`USDC_OFFERED`, 250,000,000 minor units) for 1 TSLAx (`TSLAX_WANTED`, 100,000,000 minor units), which Bob takes. Both start with the standard wallet of 1 SOL and 1,000 USDC, and Bob also holds 1 TSLAx, so the take leaves him at 1,250 USDC. The switched-offer tests re-make the offer at 1 USDC for the same 1 TSLAx, and at the same 250 USDC for 2 TSLAx. The take test asserts both sides' balances in both tokens. `test_cancel_offer_rejects_non_maker` asserts Anchor's `ConstraintHasOne` (2001), so every refusal test asserts its error code.

## 2026-10-04

- `take_offer` takes two arguments the taker signs, `minimum_token_a_out` and `maximum_token_b_in`, and refuses the take with `OfferTermsChanged` before any token moves if the vault holds less token A or the offer wants more token B than those bounds. An offer's address is its maker and `id`, so a maker could cancel an offer and re-make the same `id` at worse terms while a taker's transaction was in flight, and the transaction would trade at the new terms. `test_take_offer_rejects_switched_offer` and `test_take_offer_rejects_switched_offer_wanting_more_token_b` run that switch.

## 2026-09-29

- `make_offer` refuses an offer with zero tokens on either side, with `ZeroAmount`. An offer of a token for a different amount of itself was already refused before the handler runs, because the maker's token-A and token-B accounts would be the same account and Anchor refuses the same mutable account twice (`ConstraintDuplicateMutableAccount`); a test now pins that.

## 2026-07-07

Added this changelog. Changes prior to this date were tracked in git history only.
