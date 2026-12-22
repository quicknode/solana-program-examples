# Changelog

## 2026-12-18

### Changed

- Moved to Quasar 0.2.0 (`0.2.0-release` branch, rev `1515a67`), which builds with Solana
  CLI 4.x (SBPFv3) and Rust 1.100. The tests moved from `src/tests.rs` to `tests/` and run the
  built program under Mollusk, with the Token Extensions Program, the Classic Token Program and
  the associated token program loaded, so the transfer tests still go through a real
  `TransferChecked`.
- Instruction data, accounts and their order, the ExtraAccountMetaList bytes, the `Counter`
  layout and the custom error codes (6001 to 6004) are unchanged. The error enum now lists
  `AmountTooBig` (6000) first, unused, because Quasar 0.2.0 numbers error variants from 6000 and
  takes no explicit codes.
- Two refusals return 0.2.0's framework errors: a source token account whose owner is not the
  owner passed in fails with `token::Error::Authority` (3101) instead of `InvalidAccountData`, and
  a counter, list or delegate at the wrong address fails with `InvalidSeeds` instead of
  `InvalidPda`.
- The mints and token accounts load as `InterfaceAccount`, which accepts either token program,
  where 0.1.0 named the program for each. A call with an account of the wrong program still
  fails: the hook's checks on the mint's and the source's extensions hold only for Token
  Extensions Program accounts, and the Classic Token Program, which moves the fee, refuses
  wrapped SOL accounts of any other program. The error is then one of those checks' instead of
  `IllegalOwner`.
- `Program<..>` in 0.2.0 checks only that an account is executable, so the hook no longer
  compares the token program and associated token program accounts with their addresses. The fee
  call always goes to the Classic Token Program's address, and the hook does not call the
  associated token program.
- Quasar 0.2.0 has no helper for `TransferChecked`, so the hook builds that call to the Classic
  Token Program itself, with the same accounts and data.
- Creating the ExtraAccountMetaList now also succeeds when someone has already sent lamports to
  its address: the program tops the account up, allocates and assigns it instead of calling
  `CreateAccount`, which fails on a funded account.
