//! Pure ledger fold: port of `ledger/reducer.py`.
//!
//! Total: unknown event types are recorded in `unknown_events` and otherwise
//! ignored. No I/O, no clock, no randomness; the same event list always
//! folds to the same state.
//!
//! Day scope: the `*_today` counters belong to the UTC calendar day of the
//! events being folded. As the fold crosses into a later UTC day the
//! counters reset and `day_start_equity_lamports` becomes the equity at
//! that boundary; a `daily_loss` halt set on an earlier day self-clears at
//! the rollover (fold view only). A `DailyRollover` row records its own
//! explicit baseline and resets the counters itself.

use crate::store::{LedgerEvent, LedgerStore};
use rust_decimal::Decimal;
use serde_json::Value;
use std::collections::BTreeMap;
use std::str::FromStr;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct PositionView {
    pub mint: String,
    pub symbol: String,
    pub creator: String,
    pub ticket_id: String,
    pub correlation_id: String,
    pub price_entry: Decimal,
    pub price_peak: Decimal,
    pub token_units: i64,
    pub cost_basis_lamports: i64,
    pub deposit_lamports: i64,
    pub fees_lamports: i64,
    pub opened_ts_utc: String,
    pub last_mtm_lamports: i64,
    pub last_mtm_venue_fee_lamports: i64,
    pub last_mtm_ts_utc: String,
    pub mtm_source: String,
    pub mtm_frozen: bool,
}

impl PositionView {
    /// Last mark, or cost basis until the position has one (valuation only).
    pub fn value_lamports(&self) -> i64 {
        if self.last_mtm_ts_utc.is_empty() {
            self.cost_basis_lamports
        } else {
            self.last_mtm_lamports
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct HaltView {
    pub active: bool,
    pub reason: String,
    pub since: String,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct KillSwitchView {
    pub active: bool,
    pub source: String,
    pub since: String,
    pub flatten_requested: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct BreakerView {
    pub state: String,
    pub since: String,
    pub until: String,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ApprovalView {
    pub kind: String,
    pub consumed: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct CountersView {
    pub trades_today: i64,
    pub rejected_today: BTreeMap<String, i64>,
    pub fees_today_lamports: i64,
    pub realized_today_lamports: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LedgerState {
    pub seq: i64,
    pub source: String,
    pub day_utc: String,
    pub day_start_equity_lamports: i64,
    pub peak_equity_lamports: i64,
    pub cash_lamports: i64,
    pub positions: BTreeMap<String, PositionView>,
    pub halt: HaltView,
    pub kill_switch: KillSwitchView,
    pub breakers: BTreeMap<String, BreakerView>,
    pub approvals: BTreeMap<String, ApprovalView>,
    pub counters: CountersView,
    pub last_mtm_ts_utc: String,
    pub unknown_events: Vec<String>,
    pub strategy_kills: BTreeMap<String, String>,
    /// Lifetime totals (not day-scoped): the window-1 fold proof surface.
    pub opened_total: i64,
    pub closed_total: i64,
    pub fills_total: i64,
}

impl LedgerState {
    pub fn initial(source: &str, initial_equity_lamports: i64, day_utc: &str) -> Self {
        Self {
            seq: 0,
            source: source.to_string(),
            day_utc: day_utc.to_string(),
            day_start_equity_lamports: initial_equity_lamports,
            peak_equity_lamports: initial_equity_lamports,
            cash_lamports: initial_equity_lamports,
            positions: BTreeMap::new(),
            halt: HaltView::default(),
            kill_switch: KillSwitchView::default(),
            breakers: BTreeMap::new(),
            approvals: BTreeMap::new(),
            counters: CountersView::default(),
            last_mtm_ts_utc: String::new(),
            unknown_events: Vec::new(),
            strategy_kills: BTreeMap::new(),
            opened_total: 0,
            closed_total: 0,
            fills_total: 0,
        }
    }

    /// Cash plus open positions at mark-or-cost (the `_track_peak` valuation).
    pub fn equity_lamports(&self) -> i64 {
        self.cash_lamports
            + self
                .positions
                .values()
                .filter(|p| p.token_units > 0)
                .map(|p| p.value_lamports())
                .sum::<i64>()
    }

    fn track_peak(&mut self) {
        let equity = self.equity_lamports();
        if equity > self.peak_equity_lamports {
            self.peak_equity_lamports = equity;
        }
    }
}

fn get_i64(row: &Value, key: &str) -> i64 {
    row.get(key).and_then(Value::as_i64).unwrap_or(0)
}

fn get_str<'a>(row: &'a Value, key: &str) -> &'a str {
    row.get(key).and_then(Value::as_str).unwrap_or("")
}

fn get_decimal(row: &Value, key: &str) -> Decimal {
    match row.get(key) {
        Some(Value::String(s)) => Decimal::from_str(s).unwrap_or_default(),
        Some(Value::Number(n)) => Decimal::from_str(&n.to_string()).unwrap_or_default(),
        _ => Decimal::ZERO,
    }
}

fn roll_halt(halt: &HaltView, day: &str) -> HaltView {
    if halt.active
        && halt.reason == "daily_loss"
        && halt.since.len() >= 10
        && &halt.since[..10] < day
    {
        return HaltView::default();
    }
    halt.clone()
}

fn roll_to_event_day(state: &mut LedgerState, event_day: &str) {
    if event_day.is_empty() {
        return;
    }
    if state.day_utc.is_empty() {
        state.day_utc = event_day.to_string();
        return;
    }
    if event_day <= state.day_utc.as_str() {
        return;
    }
    let equity = state.equity_lamports();
    state.day_utc = event_day.to_string();
    state.day_start_equity_lamports = equity;
    state.counters = CountersView::default();
    state.halt = roll_halt(&state.halt, event_day);
}

/// Fold one stored row into `state` (in place; the old reducer is pure, the
/// result is identical). `deposits` maps a PositionOpened seq to its ATA
/// deposit; empty is legacy (zero deposit).
pub fn reduce(state: &mut LedgerState, event: &LedgerEvent, deposits: &BTreeMap<i64, i64>) {
    let row = &event.payload;
    let ts_utc = event.ts_utc.as_str();
    if event.event_type != "DailyRollover" {
        roll_to_event_day(state, ts_utc.get(..10).unwrap_or(""));
    }
    match event.event_type.as_str() {
        "PositionOpened" => {
            let mint = get_str(row, "mint").to_string();
            if !mint.is_empty() {
                let deposit = deposits.get(&event.seq).copied().unwrap_or(0);
                let pos = PositionView {
                    mint: mint.clone(),
                    symbol: get_str(row, "symbol").to_string(),
                    creator: get_str(row, "creator").to_string(),
                    ticket_id: get_str(row, "ticket_id").to_string(),
                    correlation_id: event.correlation_id.clone(),
                    price_entry: get_decimal(row, "price_entry"),
                    price_peak: get_decimal(row, "price_entry"),
                    token_units: get_i64(row, "token_units"),
                    cost_basis_lamports: get_i64(row, "cost_basis_lamports"),
                    deposit_lamports: deposit,
                    opened_ts_utc: {
                        let opened = get_str(row, "opened_ts_utc");
                        if opened.is_empty() {
                            ts_utc.to_string()
                        } else {
                            opened.to_string()
                        }
                    },
                    ..Default::default()
                };
                state.positions.insert(mint, pos);
                state.opened_total += 1;
                state.track_peak();
            }
        }
        "PositionClosed" => {
            let mint = get_str(row, "mint").to_string();
            state.positions.remove(&mint);
            state.counters.realized_today_lamports += get_i64(row, "realized_pnl_lamports");
            state.closed_total += 1;
            state.track_peak();
        }
        "FillRecorded" => on_fill(state, row),
        "OrderRejected" => {
            let reason = get_str(row, "reason");
            let reason = if reason.is_empty() {
                "unknown".to_string()
            } else {
                reason.to_string()
            };
            *state.counters.rejected_today.entry(reason).or_insert(0) += 1;
            let fees = get_i64(row, "fees_lamports");
            state.counters.fees_today_lamports += fees;
            state.cash_lamports -= fees;
        }
        "MarkToMarket" => on_mtm(state, row, ts_utc),
        "HaltSet" => {
            state.halt = HaltView {
                active: true,
                reason: get_str(row, "reason").to_string(),
                since: ts_utc.to_string(),
            };
        }
        "HaltCleared" => state.halt = HaltView::default(),
        "KillSwitchSet" => {
            state.kill_switch = KillSwitchView {
                active: true,
                source: get_str(row, "origin").to_string(),
                since: ts_utc.to_string(),
                flatten_requested: row
                    .get("flatten_requested")
                    .and_then(Value::as_bool)
                    .unwrap_or(false),
            };
        }
        "KillSwitchCleared" => state.kill_switch = KillSwitchView::default(),
        "StrategyKillSet" => {
            state.strategy_kills.insert(
                get_str(row, "strategy_id").to_string(),
                get_str(row, "reason").to_string(),
            );
        }
        "StrategyKillCleared" => {
            state.strategy_kills.remove(get_str(row, "strategy_id"));
        }
        "BreakerTripped" => {
            state.breakers.insert(
                {
                    let b = get_str(row, "breaker");
                    if b.is_empty() {
                        "unknown".to_string()
                    } else {
                        b.to_string()
                    }
                },
                BreakerView {
                    state: "open".to_string(),
                    since: ts_utc.to_string(),
                    until: String::new(),
                },
            );
        }
        "BreakerReset" => {
            state.breakers.insert(
                {
                    let b = get_str(row, "breaker");
                    if b.is_empty() {
                        "unknown".to_string()
                    } else {
                        b.to_string()
                    }
                },
                BreakerView {
                    state: "closed".to_string(),
                    since: ts_utc.to_string(),
                    until: String::new(),
                },
            );
        }
        "DailyRollover" => {
            let day = {
                let d = get_str(row, "day_utc");
                if d.is_empty() {
                    state.day_utc.clone()
                } else {
                    d.to_string()
                }
            };
            state.day_start_equity_lamports = match row.get("day_start_equity_lamports") {
                Some(v) => v.as_i64().unwrap_or(state.day_start_equity_lamports),
                None => state.day_start_equity_lamports,
            };
            state.counters = CountersView::default();
            state.halt = roll_halt(&state.halt, &day);
            state.day_utc = day;
        }
        "ApprovalRecorded" => {
            let id = get_str(row, "id").to_string();
            if !id.is_empty() {
                state.approvals.insert(
                    id,
                    ApprovalView {
                        kind: get_str(row, "kind").to_string(),
                        consumed: row
                            .get("consumed")
                            .and_then(Value::as_bool)
                            .unwrap_or(false),
                    },
                );
            }
        }
        "OrderPlaced" | "ConfigChanged" | "LiveWriteAttempted" | "Escalation" | "JournalNote"
        | "PromotionStageSet" | "LiveSource" => {}
        other => {
            state
                .unknown_events
                .push(format!("{}:{}", event.seq, other));
        }
    }
    state.seq = event.seq;
}

fn on_fill(state: &mut LedgerState, row: &Value) {
    let cash_delta = get_i64(row, "cash_delta_lamports");
    let fee = get_i64(row, "venue_fee_lamports") + get_i64(row, "network_cost_lamports");
    state.counters.fees_today_lamports += fee;
    state.fills_total += 1;
    let mint = get_str(row, "mint").to_string();
    let side = get_str(row, "side");
    if side == "buy" {
        state.counters.trades_today += 1;
    }
    if let Some(pos) = state.positions.get_mut(&mint) {
        if side == "buy" {
            pos.token_units += get_i64(row, "filled_units");
            pos.cost_basis_lamports -= cash_delta.min(0);
            pos.fees_lamports += fee;
        } else {
            let filled = get_i64(row, "filled_units");
            if pos.token_units > 0 && filled > 0 {
                let remaining = pos.token_units - filled;
                let deposit = pos.deposit_lamports;
                // i128 intermediates: the Python reducer uses big ints, and
                // cost_basis * filled_units overflows i64 on real ledgers.
                let reduction = ((pos.cost_basis_lamports - deposit) as i128 * filled as i128
                    / pos.token_units as i128) as i64;
                if remaining > 0 {
                    state.counters.realized_today_lamports += cash_delta - reduction;
                    let received = cash_delta + get_i64(row, "network_cost_lamports");
                    let market = (pos.last_mtm_lamports - deposit).max(0);
                    let share =
                        (market as i128 * remaining as i128 / pos.token_units as i128) as i64;
                    let mark = share.min((market - received).max(0)) + deposit;
                    let venue_share = (pos.last_mtm_venue_fee_lamports as i128 * remaining as i128
                        / pos.token_units as i128) as i64;
                    pos.token_units = remaining;
                    pos.cost_basis_lamports -= reduction;
                    pos.last_mtm_lamports = mark;
                    pos.last_mtm_venue_fee_lamports = venue_share;
                } else {
                    pos.token_units = remaining;
                    pos.cost_basis_lamports -= reduction + deposit;
                    pos.deposit_lamports = 0;
                    pos.last_mtm_lamports = 0;
                    pos.last_mtm_venue_fee_lamports = 0;
                }
            }
        }
    }
    state.cash_lamports += cash_delta;
    state.track_peak();
}

fn on_mtm(state: &mut LedgerState, row: &Value, ts_utc: &str) {
    let prices_raw = get_str(row, "prices_json");
    let prices: Value = if prices_raw.is_empty() {
        Value::Object(Default::default())
    } else {
        serde_json::from_str(prices_raw).unwrap_or(Value::Null)
    };
    if let Some(map) = prices.as_object() {
        for (mint, mark) in map {
            let Some(mark) = mark.as_object() else {
                continue;
            };
            let markv = Value::Object(mark.clone());
            let Some(pos) = state.positions.get_mut(mint) else {
                continue;
            };
            if pos.mtm_frozen {
                continue;
            }
            // The old code defaults each missing field to the position's
            // previous value.
            if markv.get("venue_fee_lamports").is_some() {
                pos.last_mtm_venue_fee_lamports = get_i64(&markv, "venue_fee_lamports");
            }
            if markv.get("mtm_lamports").is_some() {
                pos.last_mtm_lamports = get_i64(&markv, "mtm_lamports");
            }
            let spot = get_decimal(&markv, "spot");
            if spot > pos.price_peak {
                pos.price_peak = spot;
            }
            pos.last_mtm_ts_utc = {
                let t = get_str(&markv, "ts_utc");
                if t.is_empty() {
                    ts_utc.to_string()
                } else {
                    t.to_string()
                }
            };
            pos.mtm_source = {
                let s = get_str(&markv, "source");
                if s.is_empty() {
                    "curve".to_string()
                } else {
                    s.to_string()
                }
            };
        }
    }
    state.last_mtm_ts_utc = ts_utc.to_string();
    state.track_peak();
}

/// Index-cached fold position: a folded state plus the seq it covers.
/// Resuming reads only events after `state.seq` (served by the seq PK /
/// type indexes), so repeated folds never re-read the whole ledger (R-8).
#[derive(Debug, Clone)]
pub struct FoldCache {
    pub state: LedgerState,
}

impl FoldCache {
    pub fn new(state: LedgerState) -> Self {
        Self { state }
    }
}

/// Fold every event in `store` into `initial`, resuming from `cache` when
/// one is supplied and updating it in place.
pub fn fold_all(
    store: &LedgerStore,
    initial: LedgerState,
    cache: Option<&mut FoldCache>,
) -> Result<LedgerState, crate::store::LedgerError> {
    // With a cache, resume from the cached state (constructed by the caller
    // from the same genesis as `initial`); without one, fold from genesis.
    let (mut state, since) = match &cache {
        Some(c) => (c.state.clone(), c.state.seq),
        None => (initial, 0),
    };
    let events = store.read_since(since, None)?;
    let deposits = BTreeMap::new();
    for event in &events {
        reduce(&mut state, event, &deposits);
    }
    if let Some(c) = cache {
        c.state = state.clone();
    }
    Ok(state)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{AppendEvent, LedgerStore};
    use serde_json::json;

    fn append(store: &mut LedgerStore, key: &str, ty: &str, payload: Value, ts: &str) {
        store
            .append(&AppendEvent {
                ts_utc: ts.into(),
                source: "paper".into(),
                correlation_id: "desk".into(),
                idempotency_key: key.into(),
                event_type: ty.into(),
                payload,
            })
            .unwrap();
    }

    #[test]
    fn fold_counts_open_close() {
        let mut store = LedgerStore::open_in_memory().unwrap();
        append(
            &mut store,
            "o1",
            "PositionOpened",
            json!({"source":"paper","mint":"M1","price_entry":"1","token_units":100,"cost_basis_lamports":1000,"opened_ts_utc":"2026-12-02T21:26:57Z"}),
            "2026-12-02T21:26:57Z",
        );
        append(
            &mut store,
            "c1",
            "PositionClosed",
            json!({"source":"paper","mint":"M1","price_exit":"1","proceeds_lamports":900,"realized_pnl_lamports":-100,"reason":"stop_loss"}),
            "2026-12-02T22:00:00Z",
        );
        let state = fold_all(
            &store,
            LedgerState::initial("paper", 10_000, "2026-12-02"),
            None,
        )
        .unwrap();
        assert_eq!(state.opened_total, 1);
        assert_eq!(state.closed_total, 1);
        assert!(state.positions.is_empty());
    }

    #[test]
    fn cached_fold_resumes() {
        let mut store = LedgerStore::open_in_memory().unwrap();
        append(
            &mut store,
            "o1",
            "PositionOpened",
            json!({"source":"paper","mint":"M1","price_entry":"1","token_units":100,"cost_basis_lamports":1000,"opened_ts_utc":"2026-12-02T21:26:57Z"}),
            "2026-12-02T21:26:57Z",
        );
        let mut cache = FoldCache::new(LedgerState::initial("paper", 10_000, "2026-12-02"));
        let s1 = fold_all(
            &store,
            LedgerState::initial("paper", 10_000, "2026-12-02"),
            Some(&mut cache),
        )
        .unwrap();
        append(
            &mut store,
            "c1",
            "PositionClosed",
            json!({"source":"paper","mint":"M1","price_exit":"1","proceeds_lamports":900,"realized_pnl_lamports":-100,"reason":"stop_loss"}),
            "2026-12-02T22:00:00Z",
        );
        let s2 = fold_all(
            &store,
            LedgerState::initial("paper", 10_000, "2026-12-02"),
            Some(&mut cache),
        )
        .unwrap();
        assert_eq!(s1.opened_total, 1);
        assert_eq!(s2.closed_total, 1);
        assert_eq!(s2.seq, 2);
    }
}
