# pd-engine wire protocol — `pd-core-iface/1`

`pd-engine` is the line-protocol engine for the frozen pd-core interface
(`crates/pd-core/INTERFACE.md`, version `pd-core-iface/1`). It speaks
JSON lines over stdin/stdout: one JSON request per line, exactly one
JSON reply per line, in order. The engine is serialization only — every
verdict is computed by pd-core itself; the engine re-implements no
sizing formula, halt threshold or breaker constant.

## Framing

Request:

```json
{"v":"pd-core-iface/1","id":<u64>,"method":"<name>","params":{...}}
```

Reply (success):

```json
{"v":"pd-core-iface/1","id":<same>,"ok":true,"result":{...}}
```

Reply (error):

```json
{"v":"pd-core-iface/1","id":<same or null>,"ok":false,"error":{"kind":"...","message":"..."}}
```

Error kinds: `malformed_json` (line is not JSON), `malformed_request`
(not an object / missing or mistyped `id` or `method`),
`version_mismatch` (`v` is not `pd-core-iface/1`), `unknown_method`,
`invalid_params` (missing, mistyped or unparseable parameter), and
`internal` (unforeseen internal failure, caught so the process keeps
serving). The process never panics on input and keeps serving
subsequent lines after any error. Empty lines are skipped (no reply).

## Scalar encodings (lossless)

| Rust type | Wire |
| --- | --- |
| `Money` | JSON integer lamports (`*_lamports` fields) |
| `rust_decimal::Decimal` | JSON string (e.g. `"0.5"`); a bare JSON integer is accepted, a bare float is refused |
| timestamps / ages | JSON integer epoch seconds / seconds |
| counts | JSON integers |

Domain rejections are NOT protocol errors: e.g. a sizing rejection is a
successful reply whose `result.outcome` is `"rejected"`.

## Methods

### `size_position`
Params: `equity_lamports`, optional `budget` (a full RiskBudget object
with Decimal-string fractions; omitted = `RiskBudget::STANDARD`), and
`facts`: `{score (decimal string), mint_exposure_lamports,
open_positions, trades_today, liquidity_lamports,
remaining_daily_loss_budget_lamports, already_open}`.
Result: `{"outcome":"sized","size_lamports":N}` or
`{"outcome":"rejected","reject":"<max_open_positions | max_trades_per_day
| already_open | max_token_fraction | below_liquidity_floor |
size_too_small | overflow>","message":"..."}`.

### `hedge_for`
Params: `position`: `{mint, cost_basis_lamports, token_units,
entry_price (decimal string), reserve_offset (bool)}`; `marks`: array
of marks (below); `now_epoch_s`.
Result: `{"mint": "...", "state": {"kind":"hedged","instrument":
"bonding_curve_exit | sol_reserve_offset","size_lamports":N,
"trigger_price":"...","stop_fraction":"..."}}` or
`{"mint":"...","state":{"kind":"unhedged","reason":"..."}}`.

A mark is `{"mint":"...","price":"<decimal string>","ts_epoch_s":N,
"source":"..."}`. Mark arrays are used by `hedge_for` and
`attempt_close`.

### `evaluate_halts`
Params: `inputs`: `{kill_latched, halt_active, halt_reason,
cleared_today, day_start_equity_lamports, peak_equity_lamports,
mtm_age_s (integer or null), open_breakers (array of names),
mtm_interval_s}`; plus `equity_lamports`.
Result: `{"verdict":"no_halt"}`, `{"verdict":"suppressed_by_clear"}`, or
`{"verdict":"halt","reason":"kill_switch | already_latched |
corrupt_state | data_stale | daily_loss | drawdown"}`; for an open
breaker: `{"verdict":"halt","reason":"breaker_open","breaker":"<name>"}`.

### `attempt_close`
Params: `mint`, `units`, `marks`, `now_epoch_s`.
Result: `{"outcome":"priced","record":{mint, priced:true, price,
proceeds_lamports}}` or `{"outcome":"stale_exit","state":{mint,
mark_age_s (integer or null), reason},"record":{mint, priced:false,
price:null, proceeds_lamports:null}}`.

### `breaker_state` / `breaker_admit_probe` / `breaker_resolve_probe`
Breakers are pure state machines in pd-core and the engine holds no
breaker state between requests: the caller supplies the breaker's
recorded `events` and the engine replays them into a fresh pd-core
breaker, then asks pd-core for the judgement at `now_epoch_s`.

Params: `breaker`: `"data_stale" | "loss_velocity" | "exec_errors"`;
`now_epoch_s`; `events` (per breaker):
- `data_stale`: `{"kind":"tick","ts_epoch_s":N}` /
  `{"kind":"miss","ts_epoch_s":N}`; optional `subscribed` (bool) — when
  present, pd-core's silence evaluation runs at `now_epoch_s`.
- `loss_velocity`: `{"kind":"equity","ts_epoch_s":N,"equity_lamports":N}`;
  pd-core's window evaluation runs at `now_epoch_s`.
- `exec_errors`: `{"kind":"reject","ts_epoch_s":N,"reason":"..."}` /
  `{"kind":"probe_fill"}`.

`breaker_state` result: `{"breaker":"...","state":"closed | open |
half_open","is_open":bool,"parameters":{...}}` where `parameters` are
pd-core's own associated constants for that breaker (silence/window/
cooldown/bps/qualifying reasons), read from pd-core — never re-typed
values in this crate.

`breaker_admit_probe` result: `{"breaker":"...","admitted":bool}`.
`breaker_resolve_probe` params add `ok` (bool); it admits the probe
(pd-core decides) and resolves it; result:
`{"breaker":"...","admitted":bool,"resolved":bool,"state":"..."}`.

### `strategy_may_trade`
Params: `kills` (array of strategy ids), `strategy_id`, `side`
(`"buy" | "sell"`). Result: `{"may_trade":bool}` — a kill refuses that
strategy's buys, never its sells (pd-core decides).

### `strategy_cap`
Params: `equity_lamports`, `max_token_numer`, `max_token_denom`,
`strategy_basis_lamports`. Result: `{"cap_lamports":N}`.

### `validate_definition`
Params: `strategy_id`, `params` (object of integer parameters).
Result: `{"valid":true}` or `{"valid":false,"reason":"..."}`. See
`src/definitions.rs` for the validation rules (verbatim bounds from
`strategies/base.py::_STRATEGY_BOUNDS`, defaults from
`strategies/flow.py::FLOW_DEFAULTS`, section 6 / PR #192/#196 names
refused).

### `strategy_definition`
Params: `strategy_id`. Result: `{"strategy_id":"...","bounds":{param:
[min,max]},"defaults":{param:value}}`.

### `standard_budget`
No params. Result: `{"budget": { ...RiskBudget::STANDARD, fractions as
decimal strings... }}` — the compiled-in section 6 register as pd-core
holds it.
