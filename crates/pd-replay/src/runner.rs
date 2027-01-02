//! Deterministic replay runner.
//!
//! A pure function of the dataset: it folds the tick stream in file order
//! and emits one canonical-JSON line per input event carrying the running
//! per-mint aggregates, then a final summary line. No clock, no randomness,
//! no I/O — two runs over the same dataset are byte-identical.

use crate::dataset::Dataset;
use pd_ledger::canonical_json;
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Default)]
struct MintAgg {
    ticks: i64,
    buy_lamports: i64,
    sell_lamports: i64,
    last_ts_utc: String,
}

fn get_i64(v: &Value, key: &str) -> i64 {
    v.get(key).and_then(Value::as_i64).unwrap_or(0)
}

fn get_str<'a>(v: &'a Value, key: &str) -> &'a str {
    v.get(key).and_then(Value::as_str).unwrap_or("")
}

/// Run one replay over `dataset` and return the output bytes.
pub fn run_replay(dataset: &Dataset) -> Vec<u8> {
    let mut out = String::new();
    let mut mints: BTreeMap<String, MintAgg> = BTreeMap::new();
    let mut total_ticks: i64 = 0;
    for event in &dataset.events {
        total_ticks += 1;
        if get_str(event, "kind") == "tick" {
            let mint = get_str(event, "mint").to_string();
            let agg = mints.entry(mint.clone()).or_default();
            agg.ticks += 1;
            agg.buy_lamports += get_i64(event, "buy_lamports");
            agg.sell_lamports += get_i64(event, "sell_lamports");
            agg.last_ts_utc = get_str(event, "ts_utc").to_string();
            let line = json!({
                "buy_lamports": agg.buy_lamports,
                "kind": "tick_agg",
                "last_ts_utc": agg.last_ts_utc,
                "mint": mint,
                "sell_lamports": agg.sell_lamports,
                "ticks": agg.ticks,
                "ts_utc": get_str(event, "ts_utc"),
            });
            out.push_str(&canonical_json(&line).expect("aggregates are float-free"));
            out.push('\n');
        } else {
            // Non-tick rows (ledger events in derived fixtures) pass through
            // as canonical echoes so the output covers every input row.
            let line = json!({
                "kind": "echo",
                "seq": event.get("seq").cloned().unwrap_or(Value::Null),
                "type": get_str(event, "type"),
                "ts_utc": get_str(event, "ts_utc"),
            });
            out.push_str(&canonical_json(&line).expect("echo is float-free"));
            out.push('\n');
        }
    }
    let summary = json!({
        "dataset": dataset.manifest.dataset,
        "events": dataset.events.len(),
        "feed_frames": dataset.feed.len(),
        "kind": "summary",
        "mints": mints.len(),
        "total_ticks": total_ticks,
    });
    out.push_str(&canonical_json(&summary).expect("summary is float-free"));
    out.push('\n');
    out.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dataset::load_dataset;
    use std::path::PathBuf;

    fn flow_dir() -> Option<PathBuf> {
        // crates/pd-replay/../../tests/fixtures/replay/flow
        let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/replay/flow");
        if p.join("manifest.json").exists() {
            Some(p)
        } else {
            None
        }
    }

    #[test]
    fn flow_replay_is_byte_identical() {
        let Some(dir) = flow_dir() else {
            eprintln!("flow fixture not present; skipping");
            return;
        };
        let dataset = load_dataset(&dir).unwrap();
        let first = run_replay(&dataset);
        let second = run_replay(&dataset);
        assert_eq!(first, second, "two runs must be byte-identical");
        assert!(!first.is_empty());
    }
}
