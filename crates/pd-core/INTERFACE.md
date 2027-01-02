# pd-core interface — `pd-core-iface/1` (FROZEN)

Version: **pd-core-iface/1**, frozen at the end of Wave 2 (U2.2).
W3/W4 code against this boundary and may not re-implement any safety rule
locally. Changes to this surface require a new interface version.

## Rules of the boundary

- Pure, deterministic, no I/O, no clock reads — time is always an input
  (epoch seconds or an age in seconds).
- Money is `Money` (checked i64 lamports). Prices are fixed-point
  `rust_decimal::Decimal`. All arithmetic is checked: overflow/underflow
  is a typed error, never a wrap or a panic on feed-derived input.
- Safety parameters are the compiled-in §6 register (`RiskBudget::STANDARD`).
  There is no mode parameter and no paper-mode exemption mechanism
  anywhere in the schema (PR #192/#196 are not ported; see
  tests/absence.rs).

## Surface

### `Money`
Checked i64 lamports: `checked_add`, `checked_sub`, `fraction(numer, denom)`
(i128 intermediate), `lamports()`.

### `RiskBudget::STANDARD` (PRD §6, verbatim)
2% per-trade, 5% per-token, 5% daily-loss halt, 15% drawdown halt, 30%
stop, max 3 open positions, max 20 trades/day, 10× liquidity floor,
60 s mark freshness. `MIN_TRADE_LAMPORTS = 10_000_000`.

### `size_position(equity, budget, facts) -> Result<Money, Reject>`
Caps in fixed order: max_open_positions → max_trades_per_day →
already_open → per-token room → vendor formula
`min(max_trade × clamp(score, 0, 1), remaining_daily_loss_budget × 0.30)`
→ 10× liquidity floor → minimum trade size.

### `hedge_for(position, marks, now) -> HedgePlan`
Base case: the position's own bonding-curve exit; a strategy-declared
SOL reserve offset is the alternative instrument. Hedge size = cost
basis; trigger = entry × (1 − 0.30). No/stale mark or empty position →
`HedgeState::Unhedged { reason }` (explicit, logged).

### `evaluate_halts(inputs, equity) -> HaltVerdict`
Total function, fixed order: kill latch → already-latched →
human-cleared-today suppression → CorruptState (day_start ≤ 0) →
DataStale MTM (> 60 s) → daily-loss 5% (integer cross-multiplication) →
drawdown 15% (integer cross-multiplication) → open breakers.

### Marks and exits
`Mark { price, ts_epoch_s, source }`, `MarkSet`.
`attempt_close(mint, units, marks, now) -> CloseOutcome`: a mark older
than 60 s (or no mark) yields `CloseOutcome::StaleExit` with an unpriced
`CloseRecord { priced: false }`; a fresh mark yields a priced close.
Every close records `priced: bool`.

### Strategy slices
`strategy_may_trade(kills, strategy_id, side)`: a kill refuses that
strategy's buys, never its sells. `strategy_cap(...)`: per-token slice
of equity less the strategy's own basis in the mint.

### Breakers (pure state machines, exact constants)
- `DataStaleBreaker`: 120 s silence or 3 misses, 60 s cooldown,
  reset = 3 fresh ticks within 30 s.
- `LossVelocityBreaker`: 2% / rolling 15 min, 30 min cooldown,
  reset when the 5-min window loss < 0.5%.
- `ExecErrorsBreaker`: 3 qualifying rejects / 10 min, 15 min cooldown;
  qualifying reasons = {tx_dropped, slippage_exceeded,
  quote_unavailable, rpc_error}; reset by one filled probe order.
All expose `state(now)`, `is_open(now)`, `admit_probe(now)`,
`resolve_probe(now, ok)`.
