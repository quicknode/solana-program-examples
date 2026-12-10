# Counter (Anchor)

> [!NOTE]
> This is the **Anchor v1** copy of this example, on Anchor 1.2.1, the current
> stable Anchor release. Every `anchor` command on this page needs the v1 CLI:
> `avm install 1.2.1 && avm use 1.2.1`. The Anchor v2 version of this example is in
> [`../anchor`](../anchor/).

Increment a global counter stored in a [PDA](https://solana.com/docs/terminology#program-derived-address-pda). An explicit `initialize` [instruction handler](https://solana.com/docs/terminology#instruction-handler) creates the counter before [Anchor](https://solana.com/docs/terminology#anchor) can increment it.

See also: the [repository catalog](../../../README.md).

## Major concepts

- PDA seeds for global state
- `init` vs `mut` account constraints
- Instruction handlers: initialize and increment

## Setup

From `basics/counter/anchor/`:

```bash
anchor build
```

## Testing

```bash
anchor test
```

LiteSVM integration tests in `programs/counter_anchor/tests/` call handlers and assert the stored count.

## Usage

Inspect `programs/counter_anchor/src/` for seeds and handler definitions.