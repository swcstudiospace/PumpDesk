//! pd-engine: the `pd-core-iface/1` line-protocol engine.
//!
//! SERIALIZATION ONLY. This crate contains no safety math of its own: it
//! parses JSON-lines requests, constructs pd-core types, calls pd-core
//! functions, and serializes their verdicts back. It re-types no sizing
//! formula, no halt threshold and no breaker constant — breaker
//! parameters reported on the wire are read from pd-core's own
//! associated constants.
//!
//! Wire shapes are documented in PROTOCOL.md. Money is integer
//! lamports, `rust_decimal::Decimal` values are strings, timestamps are
//! integer epoch seconds.

pub mod definitions;

use pd_core::breakers::{
    BreakerState, DataStaleBreaker, ExecErrorsBreaker, LossVelocityBreaker, EXEC_ERROR_REASONS,
};
use pd_core::{
    attempt_close, evaluate_halts, hedge_for, size_position, strategy_may_trade, HaltInputs,
    HaltReason, HaltVerdict, HedgeState, Mark, MarkSet, MintFacts, Money, Position, Reject,
    RiskBudget, Side,
};
use rust_decimal::Decimal;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::str::FromStr;

pub const PROTOCOL_VERSION: &str = "pd-core-iface/1";

struct EngineError {
    kind: &'static str,
    message: String,
}

impl EngineError {
    fn invalid(message: impl Into<String>) -> Self {
        Self {
            kind: "invalid_params",
            message: message.into(),
        }
    }
}

type EResult<T> = Result<T, EngineError>;

fn get<'a>(params: &'a Map<String, Value>, key: &str) -> EResult<&'a Value> {
    params
        .get(key)
        .ok_or_else(|| EngineError::invalid(format!("missing param: {key}")))
}

fn as_obj<'a>(v: &'a Value, what: &str) -> EResult<&'a Map<String, Value>> {
    v.as_object()
        .ok_or_else(|| EngineError::invalid(format!("{what} must be a JSON object")))
}

fn req_i64(params: &Map<String, Value>, key: &str) -> EResult<i64> {
    get(params, key)?
        .as_i64()
        .ok_or_else(|| EngineError::invalid(format!("param {key} must be an integer")))
}

fn opt_i64(params: &Map<String, Value>, key: &str) -> EResult<Option<i64>> {
    match params.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_i64()
            .map(Some)
            .ok_or_else(|| EngineError::invalid(format!("param {key} must be an integer or null"))),
    }
}

fn req_u32(params: &Map<String, Value>, key: &str) -> EResult<u32> {
    let n = req_i64(params, key)?;
    u32::try_from(n)
        .map_err(|_| EngineError::invalid(format!("param {key} must be a non-negative u32")))
}

fn req_bool(params: &Map<String, Value>, key: &str) -> EResult<bool> {
    get(params, key)?
        .as_bool()
        .ok_or_else(|| EngineError::invalid(format!("param {key} must be a boolean")))
}

fn req_str<'a>(params: &'a Map<String, Value>, key: &str) -> EResult<&'a str> {
    get(params, key)?
        .as_str()
        .ok_or_else(|| EngineError::invalid(format!("param {key} must be a string")))
}

/// Decimals travel as strings (lossless). A bare JSON integer is also
/// accepted (it converts exactly); a bare float is refused — it cannot
/// carry a Decimal losslessly.
fn req_decimal(params: &Map<String, Value>, key: &str) -> EResult<Decimal> {
    let v = get(params, key)?;
    let text = match v {
        Value::String(s) => s.clone(),
        Value::Number(n) if n.is_i64() || n.is_u64() => n.to_string(),
        _ => {
            return Err(EngineError::invalid(format!(
                "param {key} must be a decimal string"
            )))
        }
    };
    Decimal::from_str(&text)
        .map_err(|_| EngineError::invalid(format!("param {key} is not a valid decimal: {text}")))
}

fn dec(d: Decimal) -> Value {
    Value::String(d.to_string())
}

fn parse_markset(params: &Map<String, Value>) -> EResult<MarkSet> {
    let arr = get(params, "marks")?
        .as_array()
        .ok_or_else(|| EngineError::invalid("param marks must be an array"))?;
    let mut marks = BTreeMap::new();
    for (i, m) in arr.iter().enumerate() {
        let mo = as_obj(m, "mark")?;
        let mint = req_str(mo, "mint")?.to_string();
        let _ = i;
        marks.insert(
            mint,
            Mark {
                price: req_decimal(mo, "price")?,
                ts_epoch_s: req_i64(mo, "ts_epoch_s")?,
                source: req_str(mo, "source")?.to_string(),
            },
        );
    }
    Ok(MarkSet { marks })
}

fn markset_json(ms: &MarkSet) -> Value {
    Value::Array(
        ms.marks
            .values()
            .map(|m| json!({"price": dec(m.price), "ts_epoch_s": m.ts_epoch_s, "source": m.source}))
            .collect(),
    )
}

fn parse_budget(params: &Map<String, Value>) -> EResult<RiskBudget> {
    match params.get("budget") {
        None | Some(Value::Null) => Ok(RiskBudget::STANDARD),
        Some(v) => {
            let b = as_obj(v, "budget")?;
            Ok(RiskBudget {
                max_trade_fraction: req_decimal(b, "max_trade_fraction")?,
                max_token_fraction: req_decimal(b, "max_token_fraction")?,
                daily_loss_halt_fraction: req_decimal(b, "daily_loss_halt_fraction")?,
                drawdown_halt_fraction: req_decimal(b, "drawdown_halt_fraction")?,
                stop_loss_pct: req_decimal(b, "stop_loss_pct")?,
                max_open_positions: req_u32(b, "max_open_positions")?,
                max_trades_per_day: req_u32(b, "max_trades_per_day")?,
                liquidity_floor_multiple: req_i64(b, "liquidity_floor_multiple")?,
                mtm_interval_s: req_i64(b, "mtm_interval_s")?,
            })
        }
    }
}

fn budget_json(b: &RiskBudget) -> Value {
    json!({
        "max_trade_fraction": dec(b.max_trade_fraction),
        "max_token_fraction": dec(b.max_token_fraction),
        "daily_loss_halt_fraction": dec(b.daily_loss_halt_fraction),
        "drawdown_halt_fraction": dec(b.drawdown_halt_fraction),
        "stop_loss_pct": dec(b.stop_loss_pct),
        "max_open_positions": b.max_open_positions,
        "max_trades_per_day": b.max_trades_per_day,
        "liquidity_floor_multiple": b.liquidity_floor_multiple,
        "mtm_interval_s": b.mtm_interval_s,
    })
}

fn do_size_position(params: &Map<String, Value>) -> EResult<Value> {
    let equity = Money::from_lamports(req_i64(params, "equity_lamports")?);
    let budget = parse_budget(params)?;
    let f = as_obj(get(params, "facts")?, "facts")?;
    let facts = MintFacts {
        score: req_decimal(f, "score")?,
        mint_exposure: Money::from_lamports(req_i64(f, "mint_exposure_lamports")?),
        open_positions: req_u32(f, "open_positions")?,
        trades_today: req_u32(f, "trades_today")?,
        liquidity: Money::from_lamports(req_i64(f, "liquidity_lamports")?),
        remaining_daily_loss_budget: Money::from_lamports(req_i64(
            f,
            "remaining_daily_loss_budget_lamports",
        )?),
        already_open: req_bool(f, "already_open")?,
    };
    match size_position(equity, &budget, &facts) {
        Ok(size) => Ok(json!({"outcome": "sized", "size_lamports": size.lamports()})),
        Err(reject) => {
            let kind = match &reject {
                Reject::MaxOpenPositions => "max_open_positions",
                Reject::MaxTradesPerDay => "max_trades_per_day",
                Reject::AlreadyOpen => "already_open",
                Reject::TokenCapExhausted => "max_token_fraction",
                Reject::BelowLiquidityFloor => "below_liquidity_floor",
                Reject::SizeTooSmall => "size_too_small",
                Reject::Overflow(_) => "overflow",
            };
            Ok(json!({"outcome": "rejected", "reject": kind, "message": reject.to_string()}))
        }
    }
}

fn do_hedge_for(params: &Map<String, Value>) -> EResult<Value> {
    let p = as_obj(get(params, "position")?, "position")?;
    let position = Position {
        mint: req_str(p, "mint")?.to_string(),
        cost_basis: Money::from_lamports(req_i64(p, "cost_basis_lamports")?),
        token_units: req_i64(p, "token_units")?,
        entry_price: req_decimal(p, "entry_price")?,
        reserve_offset: req_bool(p, "reserve_offset")?,
    };
    let marks = parse_markset(params)?;
    let now = req_i64(params, "now_epoch_s")?;
    let plan = hedge_for(&position, &marks, now);
    let state = match plan.state {
        HedgeState::Hedged {
            instrument,
            size,
            trigger_price,
            stop_fraction,
        } => json!({
            "kind": "hedged",
            "instrument": match instrument {
                pd_core::hedge::HedgeInstrument::BondingCurveExit => "bonding_curve_exit",
                pd_core::hedge::HedgeInstrument::SolReserveOffset => "sol_reserve_offset",
            },
            "size_lamports": size.lamports(),
            "trigger_price": dec(trigger_price),
            "stop_fraction": dec(stop_fraction),
        }),
        HedgeState::Unhedged { reason } => json!({"kind": "unhedged", "reason": reason}),
    };
    Ok(json!({"mint": plan.mint, "state": state}))
}

fn do_evaluate_halts(params: &Map<String, Value>) -> EResult<Value> {
    let i = as_obj(get(params, "inputs")?, "inputs")?;
    let open_breakers = match i.get("open_breakers") {
        None => Vec::new(),
        Some(v) => {
            let arr = v
                .as_array()
                .ok_or_else(|| EngineError::invalid("param open_breakers must be an array"))?;
            let mut out = Vec::new();
            for b in arr {
                out.push(
                    b.as_str()
                        .ok_or_else(|| {
                            EngineError::invalid("open_breakers entries must be strings")
                        })?
                        .to_string(),
                );
            }
            out
        }
    };
    let inputs = HaltInputs {
        kill_latched: req_bool(i, "kill_latched")?,
        halt_active: req_bool(i, "halt_active")?,
        halt_reason: match i.get("halt_reason") {
            None => String::new(),
            Some(v) => v
                .as_str()
                .ok_or_else(|| EngineError::invalid("param halt_reason must be a string"))?
                .to_string(),
        },
        cleared_today: req_bool(i, "cleared_today")?,
        day_start_equity: Money::from_lamports(req_i64(i, "day_start_equity_lamports")?),
        peak_equity: Money::from_lamports(req_i64(i, "peak_equity_lamports")?),
        mtm_age_s: opt_i64(i, "mtm_age_s")?,
        open_breakers,
        mtm_interval_s: req_i64(i, "mtm_interval_s")?,
    };
    let equity = Money::from_lamports(req_i64(params, "equity_lamports")?);
    let verdict = evaluate_halts(&inputs, equity);
    Ok(match verdict {
        HaltVerdict::NoHalt => json!({"verdict": "no_halt"}),
        HaltVerdict::SuppressedByClear => json!({"verdict": "suppressed_by_clear"}),
        HaltVerdict::Halt(reason) => match reason {
            HaltReason::BreakerOpen(name) => {
                json!({"verdict": "halt", "reason": "breaker_open", "breaker": name})
            }
            other => {
                let kind = match other {
                    HaltReason::KillSwitch => "kill_switch",
                    HaltReason::AlreadyLatched => "already_latched",
                    HaltReason::CorruptState => "corrupt_state",
                    HaltReason::DataStale => "data_stale",
                    HaltReason::DailyLoss => "daily_loss",
                    HaltReason::Drawdown => "drawdown",
                    HaltReason::BreakerOpen(_) => unreachable!(),
                };
                json!({"verdict": "halt", "reason": kind})
            }
        },
    })
}

fn close_record_json(r: &pd_core::marks::CloseRecord) -> Value {
    json!({
        "mint": r.mint,
        "priced": r.priced,
        "price": r.price.map(dec),
        "proceeds_lamports": r.proceeds_lamports,
    })
}

fn do_attempt_close(params: &Map<String, Value>) -> EResult<Value> {
    let mint = req_str(params, "mint")?.to_string();
    let units = req_i64(params, "units")?;
    let marks = parse_markset(params)?;
    let now = req_i64(params, "now_epoch_s")?;
    Ok(match attempt_close(&mint, units, &marks, now) {
        pd_core::marks::CloseOutcome::Priced(record) => {
            json!({"outcome": "priced", "record": close_record_json(&record)})
        }
        pd_core::marks::CloseOutcome::StaleExit { state, record } => json!({
            "outcome": "stale_exit",
            "state": {"mint": state.mint, "mark_age_s": state.mark_age_s, "reason": state.reason},
            "record": close_record_json(&record),
        }),
    })
}

fn do_strategy_may_trade(params: &Map<String, Value>) -> EResult<Value> {
    let kills_arr = get(params, "kills")?
        .as_array()
        .ok_or_else(|| EngineError::invalid("param kills must be an array"))?;
    let mut kills = BTreeSet::new();
    for k in kills_arr {
        kills.insert(
            k.as_str()
                .ok_or_else(|| EngineError::invalid("kills entries must be strings"))?
                .to_string(),
        );
    }
    let side = match req_str(params, "side")? {
        "buy" => Side::Buy,
        "sell" => Side::Sell,
        other => return Err(EngineError::invalid(format!("unknown side: {other}"))),
    };
    let may = strategy_may_trade(&kills, req_str(params, "strategy_id")?, side);
    Ok(json!({"may_trade": may}))
}

fn do_strategy_cap(params: &Map<String, Value>) -> EResult<Value> {
    let cap = pd_core::slice::strategy_cap(
        req_i64(params, "equity_lamports")?,
        req_i64(params, "max_token_numer")?,
        req_i64(params, "max_token_denom")?,
        req_i64(params, "strategy_basis_lamports")?,
    );
    Ok(json!({"cap_lamports": cap}))
}

fn do_validate_definition(params: &Map<String, Value>) -> EResult<Value> {
    let id = req_str(params, "strategy_id")?;
    let p = get(params, "params")?;
    match definitions::validate_definition_value(id, p) {
        Ok(()) => Ok(json!({"valid": true})),
        Err(reason) => Ok(json!({"valid": false, "reason": reason})),
    }
}

fn do_strategy_definition(params: &Map<String, Value>) -> EResult<Value> {
    let id = req_str(params, "strategy_id")?;
    let bounds = definitions::bounds_for(id)
        .ok_or_else(|| EngineError::invalid(format!("unknown strategy id: {id}")))?;
    let defaults = definitions::defaults_for(id)
        .ok_or_else(|| EngineError::invalid(format!("unknown strategy id: {id}")))?;
    Ok(json!({
        "strategy_id": id,
        "bounds": bounds.iter().map(|(k, (lo, hi))| (k.to_string(), json!([lo, hi]))).collect::<Map<_, _>>(),
        "defaults": defaults.iter().map(|(k, v)| (k.to_string(), json!(v))).collect::<Map<_, _>>(),
    }))
}

fn breaker_state_name(s: BreakerState) -> &'static str {
    match s {
        BreakerState::Closed => "closed",
        BreakerState::Open => "open",
        BreakerState::HalfOpen => "half_open",
    }
}

fn events(params: &Map<String, Value>) -> EResult<Vec<Map<String, Value>>> {
    match params.get("events") {
        None => Ok(Vec::new()),
        Some(v) => {
            let arr = v
                .as_array()
                .ok_or_else(|| EngineError::invalid("param events must be an array"))?;
            let mut out = Vec::new();
            for e in arr {
                out.push(as_obj(e, "event")?.clone());
            }
            Ok(out)
        }
    }
}

/// Replay the recorded events into a fresh pd-core breaker, exactly as a
/// caller holding that history would. No breaker state lives in the
/// engine between requests.
enum AnyBreaker {
    DataStale(DataStaleBreaker),
    LossVelocity(LossVelocityBreaker),
    ExecErrors(ExecErrorsBreaker),
}

impl AnyBreaker {
    fn build(params: &Map<String, Value>) -> EResult<(Self, Value)> {
        let name = req_str(params, "breaker")?;
        let evs = events(params)?;
        match name {
            "data_stale" => {
                let mut b = DataStaleBreaker::new();
                for e in &evs {
                    match req_str(e, "kind")? {
                        "tick" => b.note_tick(req_i64(e, "ts_epoch_s")?),
                        "miss" => b.note_miss(req_i64(e, "ts_epoch_s")?),
                        other => {
                            return Err(EngineError::invalid(format!(
                                "unknown data_stale event kind: {other}"
                            )))
                        }
                    }
                }
                let parameters = json!({
                    "silence_s": DataStaleBreaker::SILENCE_S,
                    "max_misses": DataStaleBreaker::MAX_MISSES,
                    "cooldown_s": DataStaleBreaker::COOLDOWN_S,
                    "reset_ok": DataStaleBreaker::RESET_OK,
                    "fresh_window_s": DataStaleBreaker::FRESH_WINDOW_S,
                });
                Ok((Self::DataStale(b), parameters))
            }
            "loss_velocity" => {
                let mut b = LossVelocityBreaker::new();
                for e in &evs {
                    match req_str(e, "kind")? {
                        "equity" => {
                            b.note_equity(req_i64(e, "ts_epoch_s")?, req_i64(e, "equity_lamports")?)
                        }
                        other => {
                            return Err(EngineError::invalid(format!(
                                "unknown loss_velocity event kind: {other}"
                            )))
                        }
                    }
                }
                let parameters = json!({
                    "window_s": LossVelocityBreaker::WINDOW_S,
                    "cooldown_s": LossVelocityBreaker::COOLDOWN_S,
                    "reset_window_s": LossVelocityBreaker::RESET_WINDOW_S,
                    "loss_bps": LossVelocityBreaker::LOSS_BPS,
                    "reset_bps": LossVelocityBreaker::RESET_BPS,
                });
                Ok((Self::LossVelocity(b), parameters))
            }
            "exec_errors" => {
                let mut b = ExecErrorsBreaker::new();
                for e in &evs {
                    match req_str(e, "kind")? {
                        "reject" => b.note_reject(req_i64(e, "ts_epoch_s")?, req_str(e, "reason")?),
                        "probe_fill" => b.note_probe_fill(),
                        other => {
                            return Err(EngineError::invalid(format!(
                                "unknown exec_errors event kind: {other}"
                            )))
                        }
                    }
                }
                let parameters = json!({
                    "max_rejects": ExecErrorsBreaker::MAX_REJECTS,
                    "window_s": ExecErrorsBreaker::WINDOW_S,
                    "cooldown_s": ExecErrorsBreaker::COOLDOWN_S,
                    "qualifying_reasons": EXEC_ERROR_REASONS,
                });
                Ok((Self::ExecErrors(b), parameters))
            }
            other => Err(EngineError::invalid(format!("unknown breaker: {other}"))),
        }
    }

    /// Judge the breaker at `now`. For data_stale, when the caller
    /// supplies `subscribed`, pd-core's silence evaluation runs; for
    /// loss_velocity, pd-core's window evaluation runs. Both are
    /// pd-core's own judgements.
    fn judge(&mut self, params: &Map<String, Value>, now: i64) -> EResult<BreakerState> {
        Ok(match self {
            Self::DataStale(b) => match params.get("subscribed") {
                Some(v) => {
                    let subscribed = v.as_bool().ok_or_else(|| {
                        EngineError::invalid("param subscribed must be a boolean")
                    })?;
                    b.evaluate(now, subscribed)
                }
                None => b.state(now),
            },
            Self::LossVelocity(b) => b.evaluate(now),
            Self::ExecErrors(b) => b.state(now),
        })
    }

    fn state(&mut self, now: i64) -> BreakerState {
        match self {
            Self::DataStale(b) => b.state(now),
            Self::LossVelocity(b) => b.state(now),
            Self::ExecErrors(b) => b.state(now),
        }
    }

    fn is_open(&mut self, now: i64) -> bool {
        match self {
            Self::DataStale(b) => b.is_open(now),
            Self::LossVelocity(b) => b.is_open(now),
            Self::ExecErrors(b) => b.is_open(now),
        }
    }

    fn admit_probe(&mut self, now: i64) -> bool {
        match self {
            Self::DataStale(b) => b.admit_probe(now),
            Self::LossVelocity(b) => b.admit_probe(now),
            Self::ExecErrors(b) => b.admit_probe(now),
        }
    }

    fn resolve_probe(&mut self, now: i64, ok: bool) -> bool {
        match self {
            Self::DataStale(b) => b.resolve_probe(now, ok),
            Self::LossVelocity(b) => b.resolve_probe(now, ok),
            Self::ExecErrors(b) => b.resolve_probe(now, ok),
        }
    }
}

fn do_breaker_state(params: &Map<String, Value>) -> EResult<Value> {
    let (mut b, parameters) = AnyBreaker::build(params)?;
    let now = req_i64(params, "now_epoch_s")?;
    let state = b.judge(params, now)?;
    let is_open = b.is_open(now);
    Ok(json!({
        "breaker": req_str(params, "breaker")?,
        "state": breaker_state_name(state),
        "is_open": is_open,
        "parameters": parameters,
    }))
}

fn do_breaker_admit_probe(params: &Map<String, Value>) -> EResult<Value> {
    let (mut b, _) = AnyBreaker::build(params)?;
    let now = req_i64(params, "now_epoch_s")?;
    let _ = b.judge(params, now)?;
    let admitted = b.admit_probe(now);
    Ok(json!({"breaker": req_str(params, "breaker")?, "admitted": admitted}))
}

fn do_breaker_resolve_probe(params: &Map<String, Value>) -> EResult<Value> {
    let (mut b, _) = AnyBreaker::build(params)?;
    let now = req_i64(params, "now_epoch_s")?;
    // A probe must be in flight to resolve: admit it first when the
    // caller marks this request as the probe's resolution and the
    // breaker is half-open (pd-core decides whether admission succeeds).
    let admitted = b.admit_probe(now);
    let ok = req_bool(params, "ok")?;
    let resolved = b.resolve_probe(now, ok);
    let state = b.state(now);
    Ok(json!({
        "breaker": req_str(params, "breaker")?,
        "admitted": admitted,
        "resolved": resolved,
        "state": breaker_state_name(state),
    }))
}

fn do_standard_budget(_params: &Map<String, Value>) -> EResult<Value> {
    Ok(json!({"budget": budget_json(&RiskBudget::STANDARD)}))
}

fn dispatch(method: &str, params: &Map<String, Value>) -> EResult<Value> {
    match method {
        "size_position" => do_size_position(params),
        "hedge_for" => do_hedge_for(params),
        "evaluate_halts" => do_evaluate_halts(params),
        "attempt_close" => do_attempt_close(params),
        "breaker_state" => do_breaker_state(params),
        "breaker_admit_probe" => do_breaker_admit_probe(params),
        "breaker_resolve_probe" => do_breaker_resolve_probe(params),
        "strategy_may_trade" => do_strategy_may_trade(params),
        "strategy_cap" => do_strategy_cap(params),
        "validate_definition" => do_validate_definition(params),
        "strategy_definition" => do_strategy_definition(params),
        "standard_budget" => do_standard_budget(params),
        other => Err(EngineError {
            kind: "unknown_method",
            message: format!("unknown method: {other}"),
        }),
    }
}

fn ok_reply(id: Value, result: Value) -> String {
    json!({"v": PROTOCOL_VERSION, "id": id, "ok": true, "result": result}).to_string()
}

fn err_reply(id: Value, kind: &str, message: impl Into<String>) -> String {
    json!({"v": PROTOCOL_VERSION, "id": id, "ok": false, "error": {"kind": kind, "message": message.into()}})
        .to_string()
}

/// Handle one request line, returning exactly one reply line. Never
/// panics on input: malformed lines, wrong versions, unknown methods
/// and bad parameters all become typed error replies.
pub fn handle_line(line: &str) -> String {
    let parsed: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(e) => return err_reply(Value::Null, "malformed_json", format!("invalid JSON: {e}")),
    };
    let Some(obj) = parsed.as_object() else {
        return err_reply(
            Value::Null,
            "malformed_request",
            "request must be a JSON object",
        );
    };
    let id = match obj.get("id") {
        Some(v) if v.as_u64().is_some() || v.is_null() => v.clone(),
        Some(_) => {
            return err_reply(
                Value::Null,
                "malformed_request",
                "id must be an unsigned integer",
            )
        }
        None => return err_reply(Value::Null, "malformed_request", "missing field: id"),
    };
    match obj.get("v") {
        Some(Value::String(s)) if s == PROTOCOL_VERSION => {}
        Some(Value::String(s)) => {
            return err_reply(id, "version_mismatch", format!("unsupported version: {s}"))
        }
        _ => return err_reply(id, "version_mismatch", "missing or non-string field: v"),
    }
    let Some(method) = obj.get("method").and_then(Value::as_str) else {
        return err_reply(
            id,
            "malformed_request",
            "missing or non-string field: method",
        );
    };
    let empty = Map::new();
    let params = match obj.get("params") {
        None => &empty,
        Some(Value::Object(m)) => m,
        Some(_) => return err_reply(id, "invalid_params", "params must be a JSON object"),
    };
    let method = method.to_string();
    let params = params.clone();
    // Belt and braces: even an unforeseen internal panic becomes a
    // typed error reply, never a dead process.
    match std::panic::catch_unwind(move || dispatch(&method, &params)) {
        Ok(Ok(result)) => ok_reply(id, result),
        Ok(Err(e)) => err_reply(id, e.kind, e.message),
        Err(_) => err_reply(id, "internal", "internal error while dispatching request"),
    }
}

/// Echo helper kept for the binary's `--version` line.
pub fn version_line() -> String {
    PROTOCOL_VERSION.to_string()
}

// Referenced by PROTOCOL.md examples; keeps the markset serializer
// exercised outside tests.
#[doc(hidden)]
pub fn __markset_json(ms: &MarkSet) -> Value {
    markset_json(ms)
}
