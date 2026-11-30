# Escrow: Kani model checks

Kani model-check harnesses for the escrow program, in the spirit of
[`aeyakovenko/percolator`](https://github.com/aeyakovenko/percolator), which
uses the [Kani](https://github.com/model-checking/kani) model checker to check
the arithmetic of a DeFi engine.

Kani marks a harness with `#[kani::proof]`, which is why the crate is
`kani-proofs` and the harnesses are named `proof_*`; each one is a model check:
it tries every value of its declared inputs and reports either that every
assertion held or the input that breaks one.

## What is checked

The escrow program itself does almost no arithmetic, it delegates token
movement to the SPL token program through CPIs, which Kani cannot symbolically
execute. So (exactly like percolator, which model-checks a self-contained
library) this crate models the escrow's *checkable core* as pure Rust functions
that mirror the on-chain code's arithmetic and statement ordering, and checks
the invariants the program relies on:

- `proof_token_transfer_conserves`: An SPL transfer either fails atomically or conserves the two accounts' total balance.
- `proof_close_offer_conserves_on_success`: Closing the offer account conserves lamports and empties the source.
- `proof_close_offer_conserves_lamports_unconditionally`: Lamport conservation holds with equality on every path, including the overflow error path (see below).
- `proof_take_offer_conserves_value`: A take conserves total mint A and total mint B, drains the vault, and pays the maker exactly the price.
- `proof_take_offer_honors_taker_terms`: A take either fails with `OfferTermsChanged` having moved nothing, or pays the taker at least `minimum_token_a_out` of mint A for at most `maximum_token_b_in` of mint B.
- `proof_take_offer_guard_never_overflows`: The `checked_add` conservation guards in `take_offer` are unreachable dead code.
- `proof_take_offer_guard_dead_under_spl_invariant`: Same, shown explicitly under the SPL supply invariant.
- `proof_cancel_offer_returns_all_to_maker`: Cancelling returns every vault token to the maker and conserves mint A.
- `proof_make_offer_vault_equals_offered`: After a deposit the vault holds exactly the offered amount.
- `proof_offer_id_le_bytes_roundtrip` / `proof_offer_id_seed_injective`: The PDA `id` seed encoding is a lossless, injective round-trip.

## Lamport ordering when the offer account closes

`take_offer` and `cancel_offer` close the offer account with Anchor's
`close = maker` constraint, which moves the account's lamports to the maker.
Both Anchor versions do this *compute-then-commit*: the checked addition that
credits the maker runs **before** any account is mutated, so an overflow
returns an error having changed nothing. In Anchor 1.x:

```rust
sol_destination.add_lamports(info.lamports())?;  // checked; Err leaves both untouched
**info.lamports.borrow_mut() = 0;
```

The opposite order, zeroing the offer account first and then crediting the
maker, would at `offer == dest == u64::MAX` return an error after the source was
already zeroed: lamports momentarily destroyed on the error path. The runtime
reverts a failed instruction, so it would not be exploitable, but conservation
would hold only because of that external guarantee.

`close_offer_account` models the compute-then-commit order, and
`proof_close_offer_conserves_lamports_unconditionally` checks that lamport
conservation holds with **equality on every path**, with no precondition. (This
is why it's a plain harness, not a `#[kani::should_panic]`.)

## CI

These model checks run **weekly** (and on demand) in the `.github/workflows/kani.yml`
`verify` job, alongside the other `finance/` Kani crates, the nonlinear ones
are slow, so the full Kani run is scheduled rather than gating every push/PR. A
fast `cargo test` job runs per push/PR to catch model regressions early.

## Running

```bash
# Plain unit tests (no Kani required):
cargo test

# Kani model checks (requires Kani):
cargo install --locked kani-verifier && cargo kani setup   # one-time
cargo kani
```
