# Changelog

## 2026-12-17

### Fixed

- `create_token` works when the mint address already holds lamports. It used the System Program's
  `CreateAccount` only, which refuses such an address, so anyone could block the token by sending
  SOL to the mint address first. It now tops the address up to the rent minimum, then calls
  `Allocate` and `Assign`.

## 2026-07-07

Added this changelog. Changes prior to this date were tracked in git history only.
