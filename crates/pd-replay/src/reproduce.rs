//! Window-1 halt/breaker reproduction (PRD U2.3).
//!
//! Feeds the recorded window-1 event series through pd-ledger's fold and
//! pd-core's `evaluate_halts` / `ExecErrorsBreaker`, and MEASURES how many
//! of the recorded rows reproduce. Nothing here assumes the answer: the
//! report carries the measured first-trip seqs and trip counts next to
//! the recorded ones.
//!
//! Method: fold the ledger event by event. After each event, evaluate
//! halts on the folded state (day-start / peak / halt latch / strategy
//! kills from the fold; equity = fold equity, cash + mark-or-cost
//! position values — window-1 has no MarkToMarket rows, so the fold
//! equity is exactly the old engine's equity; it reproduces both
//! recorded halt equities to the lamport). `mtm_age_s` is 0: the equity
//! is ledger-derived at the event's own timestamp, not a stale mark.
//! `cleared_today` tracks HaltCleared rows seen so far. A prediction
//! counts once per reason per UTC day (the first boundary at which the
//! verdict fires). Breakers: every OrderRejected feeds the
//! ExecErrorsBreaker at its recorded timestamp; trips are counted on
//! closed→open transitions.

use crate::ts::parse_ts_utc;
use pd_core::{evaluate_halts, ExecErrorsBreaker, HaltInputs, HaltReason, HaltVerdict, Money};
use pd_ledger::fold::reduce;
use pd_ledger::{LedgerState, LedgerStore};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, PartialEq)]
pub struct ReproductionReport {
    pub events: i64,
    pub recorded_haltset: usize,
    pub recorded_daily_loss: usize,
    pub recorded_drawdown: usize,
    /// First seq at which a daily-loss verdict fired, per UTC day.
    pub predicted_daily_loss_first_seq: Vec<i64>,
    /// First seq at which a drawdown verdict fired, per UTC day.
    pub predicted_drawdown_first_seq: Vec<i64>,
    /// Recorded HaltSet seqs by reason.
    pub recorded_daily_loss_seq: Vec<i64>,
    pub recorded_drawdown_seq: Vec<i64>,
    /// A recorded halt counts as reproduced when a same-reason prediction
    /// fires on the same UTC day at or before the recorded seq.
    pub reproduced_daily_loss: usize,
    pub reproduced_drawdown: usize,
    pub recorded_breaker_trips: usize,
    pub measured_breaker_trips: usize,
    /// Distinct qualifying-reject clusters (3-in-10-min, split by the
    /// recorded BreakerReset rows): the recorded 15 trip rows cluster
    /// into this many distinct episodes — the old BreakerSet.refresh
    /// re-appended a trip row on successive engine cycles for one
    /// cluster while it stayed in the window, so the row count is not
    /// an episode count.
    pub distinct_breaker_clusters: usize,
}

pub fn reproduce_window1(path: &Path) -> Result<ReproductionReport, pd_ledger::LedgerError> {
    let store = LedgerStore::open(path)?;
    let initial_equity: i64 = store
        .get_meta("initial_equity_lamports")?
        .and_then(|v| v.parse().ok())
        .unwrap_or(10_000_000_000);
    let events = store.read_all()?;
    let mut state = LedgerState::initial("paper", initial_equity, "2026-12-02");
    let deposits = BTreeMap::new();
    let mut cleared_days: Vec<String> = Vec::new();
    let mut predicted_daily: Vec<(String, i64)> = Vec::new();
    let mut predicted_dd: Vec<(String, i64)> = Vec::new();
    let mut recorded_daily_seq = Vec::new();
    let mut recorded_dd_seq = Vec::new();
    let mut recorded_trips = 0usize;
    let mut breaker = ExecErrorsBreaker::new();
    let mut measured_trips = 0usize;
    let mut breaker_was_open = false;
    // Distinct-cluster model: trip at 3 qualifying rejects in 10 min
    // while closed; a recorded BreakerReset closes the episode.
    let mut cluster_window: Vec<i64> = Vec::new();
    let mut cluster_open = false;
    let mut distinct_clusters = 0usize;

    for event in &events {
        let day = event.ts_utc.get(..10).unwrap_or("").to_string();
        match event.event_type.as_str() {
            "HaltSet" => match event.payload.get("reason").and_then(|v| v.as_str()) {
                Some("daily_loss") => recorded_daily_seq.push(event.seq),
                Some("drawdown") => recorded_dd_seq.push(event.seq),
                _ => {}
            },
            "HaltCleared" => cleared_days.push(day.clone()),
            "BreakerTripped" => recorded_trips += 1,
            "BreakerReset" => {
                cluster_open = false;
                cluster_window.clear();
            }
            "OrderRejected" => {
                if let (Ok(ts), Some(reason)) = (
                    parse_ts_utc(&event.ts_utc),
                    event.payload.get("reason").and_then(|v| v.as_str()),
                ) {
                    breaker.note_reject(ts, reason);
                    let open = breaker.is_open(ts);
                    if open && !breaker_was_open {
                        measured_trips += 1;
                    }
                    breaker_was_open = open;
                    if pd_core::breakers::EXEC_ERROR_REASONS.contains(&reason) {
                        cluster_window.push(ts);
                        cluster_window.retain(|t| *t >= ts - 600);
                        if !cluster_open && cluster_window.len() >= 3 {
                            cluster_open = true;
                            distinct_clusters += 1;
                        }
                    }
                }
            }
            _ => {}
        }
        reduce(&mut state, event, &deposits);
        // Evaluate halts on the post-event folded state.
        let open_breakers: Vec<String> = state
            .breakers
            .iter()
            .filter(|(_, b)| b.state == "open")
            .map(|(k, _)| k.clone())
            .collect();
        let inputs = HaltInputs {
            kill_latched: state.kill_switch.active,
            halt_active: state.halt.active,
            halt_reason: state.halt.reason.clone(),
            cleared_today: cleared_days.iter().any(|d| d == &day),
            day_start_equity: Money(state.day_start_equity_lamports),
            peak_equity: Money(state.peak_equity_lamports),
            mtm_age_s: Some(0),
            open_breakers,
            mtm_interval_s: 60,
        };
        let verdict = evaluate_halts(&inputs, Money(state.equity_lamports()));
        if verdict == HaltVerdict::Halt(HaltReason::DailyLoss)
            && !predicted_daily.iter().any(|(d, _)| d == &day)
        {
            predicted_daily.push((day.clone(), event.seq));
        } else if verdict == HaltVerdict::Halt(HaltReason::Drawdown)
            && !predicted_dd.iter().any(|(d, _)| d == &day)
        {
            predicted_dd.push((day.clone(), event.seq));
        }
    }

    let reproduced = |recorded: &[i64],
                      predicted: &[(String, i64)],
                      events: &[pd_ledger::LedgerEvent]|
     -> usize {
        recorded
            .iter()
            .copied()
            .filter(|seq| {
                let day = events
                    .iter()
                    .find(|e| e.seq == *seq)
                    .map(|e| e.ts_utc.get(..10).unwrap_or("").to_string())
                    .unwrap_or_default();
                predicted.iter().any(|(d, s)| d == &day && *s <= *seq)
            })
            .count()
    };
    let reproduced_daily_loss = reproduced(&recorded_daily_seq, &predicted_daily, &events);
    let reproduced_drawdown = reproduced(&recorded_dd_seq, &predicted_dd, &events);

    Ok(ReproductionReport {
        events: events.len() as i64,
        recorded_haltset: recorded_daily_seq.len() + recorded_dd_seq.len(),
        recorded_daily_loss: recorded_daily_seq.len(),
        recorded_drawdown: recorded_dd_seq.len(),
        predicted_daily_loss_first_seq: predicted_daily.iter().map(|(_, s)| *s).collect(),
        predicted_drawdown_first_seq: predicted_dd.iter().map(|(_, s)| *s).collect(),
        recorded_daily_loss_seq: recorded_daily_seq,
        recorded_drawdown_seq: recorded_dd_seq,
        reproduced_daily_loss,
        reproduced_drawdown,
        recorded_breaker_trips: recorded_trips,
        measured_breaker_trips: measured_trips,
        distinct_breaker_clusters: distinct_clusters,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fixture_path() -> Option<PathBuf> {
        if let Ok(p) = std::env::var("PD_WINDOW1_LEDGER") {
            let p = PathBuf::from(p);
            if p.exists() {
                return Some(p);
            }
        }
        let default = PathBuf::from(
            "/data/dev/scratch/pumpdesk-actuarial-rewrite-2027-01-02/fixtures/window-1/ledger.sqlite",
        );
        if default.exists() {
            Some(default)
        } else {
            None
        }
    }

    #[test]
    fn window1_reproduction_is_measured() {
        let Some(path) = fixture_path() else {
            eprintln!("window-1 fixture not staged; skipping");
            return;
        };
        let report = reproduce_window1(&path).unwrap();
        // Recorded ground truth (verified from the ledger itself).
        assert_eq!(report.events, 20_297);
        assert_eq!(report.recorded_haltset, 2);
        assert_eq!(report.recorded_daily_loss_seq, vec![6383]);
        assert_eq!(report.recorded_drawdown_seq, vec![11346]);
        assert_eq!(report.recorded_breaker_trips, 15);
        // Measured reproduction (printed, and pinned to the measured run
        // of 2027-01-02): both halts reproduce (first predictions at seq
        // 6327 daily_loss and seq 11340 drawdown, same UTC days, at or
        // before the recorded seqs — the harness evaluates at every
        // event boundary, the old engine at order cycles). The pd-core
        // streaming ExecErrorsBreaker trips 10 times; the recorded 15
        // rows are 7 distinct reject clusters (the old refresh cycle
        // re-appended trips for one cluster).
        eprintln!("window-1 reproduction report: {report:?}");
        assert_eq!(report.reproduced_daily_loss, 1);
        assert_eq!(report.reproduced_drawdown, 1);
        assert_eq!(report.measured_breaker_trips, 10);
        assert_eq!(report.distinct_breaker_clusters, 7);
    }
}
