//! Conformance suite for the pd-engine line protocol.
//!
//! Differential by construction: every protocol answer is compared
//! against a direct pd-core call on the same inputs — never against a
//! snapshot recorded in this crate.

use pd_core::{
    attempt_close, evaluate_halts, hedge_for, size_position, strategy_may_trade, HaltInputs,
    HaltVerdict, HedgeState, Mark, MarkSet, MintFacts, Money, Position, RiskBudget, Side,
};
use pd_engine::definitions::{
    bounds_for, defaults_for, validate_definition, FORBIDDEN_PARAM_NAMES, STRATEGY_IDS,
};
use pd_engine::handle_line;
use rust_decimal_macros::dec;
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

fn call(id: u64, method: &str, params: Value) -> Value {
    let line =
        json!({"v": "pd-core-iface/1", "id": id, "method": method, "params": params}).to_string();
    let reply: Value = serde_json::from_str(&handle_line(&line)).unwrap();
    assert_eq!(reply["v"], "pd-core-iface/1");
    assert_eq!(reply["id"], id);
    assert_eq!(reply["ok"], true, "method {method} failed: {reply}");
    reply["result"].clone()
}

fn facts_json(score: &str) -> Value {
    json!({
        "score": score,
        "mint_exposure_lamports": 0,
        "open_positions": 0,
        "trades_today": 0,
        "liquidity_lamports": 10000000000i64,
        "remaining_daily_loss_budget_lamports": 500000000i64,
        "already_open": false,
    })
}

fn facts(score: rust_decimal::Decimal) -> MintFacts {
    MintFacts {
        score,
        mint_exposure: Money::ZERO,
        open_positions: 0,
        trades_today: 0,
        liquidity: Money(10_000_000_000),
        remaining_daily_loss_budget: Money(500_000_000),
        already_open: false,
    }
}

#[test]
fn size_position_round_trip_matches_pd_core() {
    // Vendor-formula fixture from pd-core's own tests: size 150M.
    let direct = size_position(
        Money(10_000_000_000),
        &RiskBudget::STANDARD,
        &facts(dec!(1)),
    )
    .unwrap();
    let result = call(
        1,
        "size_position",
        json!({"equity_lamports": 10000000000i64, "facts": facts_json("1")}),
    );
    assert_eq!(result["outcome"], "sized");
    assert_eq!(result["size_lamports"], direct.lamports());

    // Score clamping, differential over several scores.
    for (wire, score) in [
        ("0", dec!(0)),
        ("0.5", dec!(0.5)),
        ("2", dec!(2)),
        ("-1", dec!(-1)),
    ] {
        let mut f = facts(score);
        f.remaining_daily_loss_budget = Money(10_000_000_000);
        let direct = size_position(Money(10_000_000_000), &RiskBudget::STANDARD, &f);
        let mut fj = facts_json(wire);
        fj["remaining_daily_loss_budget_lamports"] = json!(10000000000i64);
        let result = call(
            2,
            "size_position",
            json!({"equity_lamports": 10000000000i64, "facts": fj}),
        );
        match direct {
            Ok(size) => assert_eq!(result["size_lamports"], size.lamports(), "score {wire}"),
            Err(_) => assert_eq!(result["outcome"], "rejected", "score {wire}"),
        }
    }

    // Rejections are domain verdicts in the result, matching pd-core.
    for (patch, kind) in [
        (json!({"open_positions": 3}), "max_open_positions"),
        (json!({"trades_today": 20}), "max_trades_per_day"),
        (json!({"already_open": true}), "already_open"),
        (json!({"liquidity_lamports": 1}), "below_liquidity_floor"),
    ] {
        let mut fj = facts_json("1");
        for (k, v) in patch.as_object().unwrap() {
            fj[k] = v.clone();
        }
        let result = call(
            3,
            "size_position",
            json!({"equity_lamports": 10000000000i64, "facts": fj}),
        );
        assert_eq!(result["outcome"], "rejected");
        assert_eq!(result["reject"], kind);
    }
}

#[test]
fn hedge_for_round_trip_matches_pd_core() {
    let position = Position {
        mint: "M1".to_string(),
        cost_basis: Money(200_000_000),
        token_units: 1_000,
        entry_price: dec!(100),
        reserve_offset: false,
    };
    let mut marks = BTreeMap::new();
    marks.insert(
        "M1".to_string(),
        Mark {
            price: dec!(100),
            ts_epoch_s: 1_000,
            source: "curve".to_string(),
        },
    );
    let direct = hedge_for(&position, &MarkSet { marks }, 1_000);
    let result = call(
        4,
        "hedge_for",
        json!({
            "position": {"mint": "M1", "cost_basis_lamports": 200000000, "token_units": 1000, "entry_price": "100", "reserve_offset": false},
            "marks": [{"mint": "M1", "price": "100", "ts_epoch_s": 1000, "source": "curve"}],
            "now_epoch_s": 1000,
        }),
    );
    match direct.state {
        HedgeState::Hedged {
            size,
            trigger_price,
            stop_fraction,
            ..
        } => {
            assert_eq!(result["state"]["kind"], "hedged");
            assert_eq!(result["state"]["instrument"], "bonding_curve_exit");
            assert_eq!(result["state"]["size_lamports"], size.lamports());
            assert_eq!(result["state"]["trigger_price"], trigger_price.to_string());
            assert_eq!(result["state"]["stop_fraction"], stop_fraction.to_string());
        }
        other => panic!("expected hedged, got {other:?}"),
    }

    // No mark -> explicitly unhedged, same reason as pd-core.
    let direct = hedge_for(&position, &MarkSet::default(), 1_000);
    let result = call(
        5,
        "hedge_for",
        json!({
            "position": {"mint": "M1", "cost_basis_lamports": 200000000, "token_units": 1000, "entry_price": "100", "reserve_offset": false},
            "marks": [],
            "now_epoch_s": 1000,
        }),
    );
    match direct.state {
        HedgeState::Unhedged { reason } => {
            assert_eq!(result["state"]["kind"], "unhedged");
            assert_eq!(result["state"]["reason"], reason);
        }
        other => panic!("expected unhedged, got {other:?}"),
    }
}

fn halt_inputs() -> HaltInputs {
    HaltInputs {
        kill_latched: false,
        halt_active: false,
        halt_reason: String::new(),
        cleared_today: false,
        day_start_equity: Money(11_199_334_846),
        peak_equity: Money(11_695_959_317),
        mtm_age_s: Some(5),
        open_breakers: Vec::new(),
        mtm_interval_s: 60,
    }
}

fn halt_params(equity: i64) -> Value {
    json!({
        "inputs": {
            "kill_latched": false, "halt_active": false, "halt_reason": "", "cleared_today": false,
            "day_start_equity_lamports": 11199334846i64, "peak_equity_lamports": 11695959317i64,
            "mtm_age_s": 5, "open_breakers": [], "mtm_interval_s": 60,
        },
        "equity_lamports": equity,
    })
}

#[test]
fn evaluate_halts_round_trip_matches_pd_core() {
    // Window-1 daily-loss fixture point from pd-core's tests.
    let direct = evaluate_halts(&halt_inputs(), Money(10_602_148_090));
    assert_eq!(direct, HaltVerdict::Halt(pd_core::HaltReason::DailyLoss));
    let result = call(6, "evaluate_halts", halt_params(10_602_148_090));
    assert_eq!(result, json!({"verdict": "halt", "reason": "daily_loss"}));

    // Same equity as day start: no halt, both sides.
    let direct = evaluate_halts(&halt_inputs(), Money(11_199_334_846));
    assert_eq!(direct, HaltVerdict::NoHalt);
    let result = call(7, "evaluate_halts", halt_params(11_199_334_846));
    assert_eq!(result, json!({"verdict": "no_halt"}));

    // Kill latch wins over everything.
    let mut p = halt_params(1);
    p["inputs"]["kill_latched"] = json!(true);
    let result = call(8, "evaluate_halts", p);
    assert_eq!(result, json!({"verdict": "halt", "reason": "kill_switch"}));

    // Stale MTM fails closed.
    let mut p = halt_params(11_199_334_846);
    p["inputs"]["mtm_age_s"] = json!(61);
    let result = call(9, "evaluate_halts", p);
    assert_eq!(result, json!({"verdict": "halt", "reason": "data_stale"}));

    // Open breaker surfaces its name.
    let mut p = halt_params(11_199_334_846);
    p["inputs"]["open_breakers"] = json!(["data_stale"]);
    let result = call(10, "evaluate_halts", p);
    assert_eq!(
        result,
        json!({"verdict": "halt", "reason": "breaker_open", "breaker": "data_stale"})
    );
}

#[test]
fn attempt_close_round_trip_matches_pd_core() {
    let mut marks = BTreeMap::new();
    marks.insert(
        "M1".to_string(),
        Mark {
            price: dec!(2),
            ts_epoch_s: 970,
            source: "curve".to_string(),
        },
    );
    let ms = MarkSet { marks };
    let direct = attempt_close("M1", 100, &ms, 1_000);
    let result = call(
        11,
        "attempt_close",
        json!({"mint": "M1", "units": 100, "marks": [{"mint": "M1", "price": "2", "ts_epoch_s": 970, "source": "curve"}], "now_epoch_s": 1000}),
    );
    match direct {
        pd_core::marks::CloseOutcome::Priced(r) => {
            assert_eq!(result["outcome"], "priced");
            assert_eq!(result["record"]["priced"], true);
            assert_eq!(
                result["record"]["proceeds_lamports"],
                r.proceeds_lamports.unwrap()
            );
        }
        other => panic!("expected priced, got {other:?}"),
    }

    // Stale mark: unpriced stale_exit, age carried.
    let result = call(
        12,
        "attempt_close",
        json!({"mint": "M1", "units": 100, "marks": [{"mint": "M1", "price": "2", "ts_epoch_s": 939, "source": "curve"}], "now_epoch_s": 1000}),
    );
    assert_eq!(result["outcome"], "stale_exit");
    assert_eq!(result["state"]["mark_age_s"], 61);
    assert_eq!(result["record"]["priced"], false);
}

#[test]
fn breaker_state_round_trip_matches_pd_core() {
    // DataStale: 3 misses trip, cooldown 60s -> half-open (pd-core tests).
    let mut direct = pd_core::DataStaleBreaker::new();
    direct.note_tick(0);
    direct.note_miss(10);
    direct.note_miss(20);
    direct.note_miss(30);
    let events = json!([
        {"kind": "tick", "ts_epoch_s": 0},
        {"kind": "miss", "ts_epoch_s": 10},
        {"kind": "miss", "ts_epoch_s": 20},
        {"kind": "miss", "ts_epoch_s": 30},
    ]);
    let result = call(
        13,
        "breaker_state",
        json!({"breaker": "data_stale", "now_epoch_s": 30, "events": events}),
    );
    assert_eq!(result["state"], "open");
    assert_eq!(result["is_open"], direct.is_open(30));
    assert_eq!(
        result["parameters"]["silence_s"],
        pd_core::DataStaleBreaker::SILENCE_S
    );
    assert_eq!(
        result["parameters"]["cooldown_s"],
        pd_core::DataStaleBreaker::COOLDOWN_S
    );
    let result = call(
        14,
        "breaker_state",
        json!({"breaker": "data_stale", "now_epoch_s": 90, "events": [
            {"kind": "tick", "ts_epoch_s": 0},
            {"kind": "miss", "ts_epoch_s": 10},
            {"kind": "miss", "ts_epoch_s": 20},
            {"kind": "miss", "ts_epoch_s": 30},
        ]}),
    );
    assert_eq!(result["state"], "half_open");

    // LossVelocity: 2.1% window drop trips (pd-core tests).
    let result = call(
        15,
        "breaker_state",
        json!({"breaker": "loss_velocity", "now_epoch_s": 120, "events": [
            {"kind": "equity", "ts_epoch_s": 0, "equity_lamports": 10000000000i64},
            {"kind": "equity", "ts_epoch_s": 60, "equity_lamports": 9900000000i64},
            {"kind": "equity", "ts_epoch_s": 120, "equity_lamports": 9790000000i64},
        ]}),
    );
    assert_eq!(result["state"], "open");
    assert_eq!(
        result["parameters"]["loss_bps"],
        pd_core::LossVelocityBreaker::LOSS_BPS
    );

    // ExecErrors: only qualifying reasons count (pd-core tests).
    let result = call(
        16,
        "breaker_state",
        json!({"breaker": "exec_errors", "now_epoch_s": 30, "events": [
            {"kind": "reject", "ts_epoch_s": 0, "reason": "data_stale"},
            {"kind": "reject", "ts_epoch_s": 10, "reason": "tx_dropped"},
            {"kind": "reject", "ts_epoch_s": 20, "reason": "slippage_exceeded"},
            {"kind": "reject", "ts_epoch_s": 30, "reason": "rpc_error"},
        ]}),
    );
    assert_eq!(result["state"], "open");
    assert_eq!(
        result["parameters"]["max_rejects"],
        pd_core::ExecErrorsBreaker::MAX_REJECTS
    );

    // Probe admission only in half-open.
    let admitted = call(
        17,
        "breaker_admit_probe",
        json!({"breaker": "data_stale", "now_epoch_s": 90, "events": [
            {"kind": "tick", "ts_epoch_s": 0},
            {"kind": "miss", "ts_epoch_s": 10},
            {"kind": "miss", "ts_epoch_s": 20},
            {"kind": "miss", "ts_epoch_s": 30},
        ]}),
    );
    assert_eq!(admitted["admitted"], true);
    let admitted = call(
        18,
        "breaker_admit_probe",
        json!({"breaker": "data_stale", "now_epoch_s": 30, "events": []}),
    );
    assert_eq!(admitted["admitted"], false);
}

#[test]
fn strategy_slice_round_trips_match_pd_core() {
    let mut kills = BTreeSet::new();
    kills.insert("legacy_screening".to_string());
    for (strategy, side, wire) in [
        ("legacy_screening", Side::Buy, "buy"),
        ("legacy_screening", Side::Sell, "sell"),
        ("mean_reversion", Side::Buy, "buy"),
    ] {
        let direct = strategy_may_trade(&kills, strategy, side);
        let result = call(
            19,
            "strategy_may_trade",
            json!({"kills": ["legacy_screening"], "strategy_id": strategy, "side": wire}),
        );
        assert_eq!(result["may_trade"], direct);
    }
    let direct = pd_core::slice::strategy_cap(10_000_000_000, 5, 100, 125_000_000);
    let result = call(
        20,
        "strategy_cap",
        json!({"equity_lamports": 10000000000i64, "max_token_numer": 5, "max_token_denom": 100, "strategy_basis_lamports": 125000000}), // pragma: allowlist secret: strategy_basis_lamports is a lamports amount field name, not a credential
    );
    assert_eq!(result["cap_lamports"], direct);
}

#[test]
fn validate_definition_via_protocol() {
    let ok = call(
        21,
        "validate_definition",
        json!({"strategy_id": "momentum_breakout", "params": {"breakout_bps": 500}}),
    );
    assert_eq!(ok["valid"], true);
    let bad = call(
        22,
        "validate_definition",
        json!({"strategy_id": "momentum_breakout", "params": {"breakout_bps": 500, "daily_loss_halt_fraction": 1}}),
    );
    assert_eq!(bad["valid"], false);
    assert!(bad["reason"]
        .as_str()
        .unwrap()
        .contains("daily_loss_halt_fraction"));
}

/// (a) Audit: no strategy parameter name, across all 8 definitions,
/// intersects the section 6 register / exemption name set.
#[test]
fn cannot_widen_risk_param_name_audit() {
    for id in STRATEGY_IDS {
        let bounds = bounds_for(id).unwrap_or_else(|| panic!("known id {id}"));
        for name in bounds.keys() {
            assert!(
                !FORBIDDEN_PARAM_NAMES.contains(name),
                "strategy {id} parameter {name} reaches for the safety register"
            );
        }
        // The declared defaults are valid definitions.
        let defaults = defaults_for(id).unwrap();
        if !defaults.is_empty() {
            let params: Map<String, Value> = defaults
                .iter()
                .map(|(k, v)| (k.to_string(), json!(v)))
                .collect();
            assert!(
                validate_definition(id, &params).is_ok(),
                "defaults for {id} must validate"
            );
        }
    }
}

/// (b) For every strategy id: bound-extreme parameter sets validate, and
/// sizing driven through the protocol still obeys the section 6 caps as
/// pd-core enforces them (2% per trade, 5% per token, 3 positions,
/// 20 trades/day).
#[test]
fn cannot_widen_risk_sizing_caps_hold_for_all_strategies() {
    let equity: i64 = 10_000_000_000;
    for id in STRATEGY_IDS {
        let bounds = bounds_for(id).unwrap();
        for extreme in ["min", "max"] {
            let mut params = Map::new();
            for (name, (lo, hi)) in &bounds {
                params.insert(
                    name.to_string(),
                    json!(if extreme == "min" { lo } else { hi }),
                );
            }
            if !bounds.is_empty() {
                let checked = call(
                    30,
                    "validate_definition",
                    json!({"strategy_id": id, "params": params}),
                );
                assert_eq!(
                    checked["valid"], true,
                    "{id} {extreme} extremes must validate: {checked}"
                );
            }
            // Extreme generosity in the facts: score pinned at the clamp,
            // effectively unbounded budget/liquidity. The caps are
            // pd-core's, so the size still cannot exceed 2% of equity.
            let result = call(
                31,
                "size_position",
                json!({
                    "equity_lamports": equity,
                    "facts": {
                        "score": "1", "mint_exposure_lamports": 0, "open_positions": 0, "trades_today": 0,
                        "liquidity_lamports": 9000000000000i64,
                        "remaining_daily_loss_budget_lamports": 9000000000000i64,
                        "already_open": false,
                    },
                }),
            );
            assert_eq!(result["outcome"], "sized", "{id} {extreme}");
            let size = result["size_lamports"].as_i64().unwrap();
            assert!(
                size <= equity * 2 / 100,
                "{id} {extreme}: size {size} exceeds 2% of equity"
            );
            assert!(
                size <= equity * 5 / 100,
                "{id} {extreme}: size {size} exceeds 5% per-token cap"
            );
        }
        // Position and trade-count caps reject outright, per strategy context.
        for (patch, kind) in [
            (json!({"open_positions": 3}), "max_open_positions"),
            (json!({"trades_today": 20}), "max_trades_per_day"),
        ] {
            let mut f = facts_json("1");
            for (k, v) in patch.as_object().unwrap() {
                f[k] = v.clone();
            }
            let result = call(
                32,
                "size_position",
                json!({"equity_lamports": equity, "facts": f}),
            );
            assert_eq!(result["reject"], kind, "{id}");
        }
    }
}

/// (c) A definition carrying an exemption/register field is refused.
#[test]
fn cannot_widen_risk_exemption_field_refused() {
    for field in [
        "daily_loss_halt_fraction",
        concat!("paper_daily_loss", "_halt_fraction"),
        concat!("paper_drawdown", "_halt_fraction"),
    ] {
        let mut params = Map::new();
        params.insert("breakout_bps".to_string(), json!(10));
        params.insert(field.to_string(), json!(1));
        let err = validate_definition("momentum_breakout", &params).unwrap_err();
        assert!(err.contains(field));
        let via = call(
            33,
            "validate_definition",
            json!({"strategy_id": "momentum_breakout", "params": params}),
        );
        assert_eq!(via["valid"], false);
    }
}

struct EngineProc {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl EngineProc {
    fn spawn() -> Self {
        let mut child = Command::new(env!("CARGO_BIN_EXE_pd-engine"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        Self {
            child,
            stdin,
            stdout,
        }
    }

    fn ask(&mut self, line: &str) -> Value {
        writeln!(self.stdin, "{line}").unwrap();
        self.stdin.flush().unwrap();
        let mut reply = String::new();
        self.stdout.read_line(&mut reply).unwrap();
        serde_json::from_str(&reply)
            .unwrap_or_else(|_| panic!("non-JSON reply to {line:?}: {reply}"))
    }
}

/// Fuzz-lite: a fixed corpus of malformed lines, each yields an error
/// reply from the running binary, and the engine still answers a valid
/// request afterwards.
#[test]
fn no_panic_fuzz_lite_binary_survives() {
    let corpus = [
        "not json at all",
        "{",
        "[]",
        "42",
        "\"a string\"",
        "{\"v\":\"pd-core-iface/1\"}",
        "{\"v\":\"pd-core-iface/1\",\"id\":\"x\",\"method\":\"size_position\",\"params\":{}}",
        "{\"v\":\"pd-core-iface/2\",\"id\":1,\"method\":\"size_position\",\"params\":{}}",
        "{\"v\":\"pd-core-iface/1\",\"id\":1,\"method\":\"no_such_method\",\"params\":{}}",
        "{\"v\":\"pd-core-iface/1\",\"id\":2,\"method\":\"size_position\",\"params\":{\"equity_lamports\":\"lots\",\"facts\":{}}}",
        "{\"v\":\"pd-core-iface/1\",\"id\":3,\"method\":\"size_position\",\"params\":{\"equity_lamports\":18446744073709551615,\"facts\":{}}}",
        "{\"v\":\"pd-core-iface/1\",\"id\":4,\"method\":\"size_position\",\"params\":[]}",
        "{\"v\":\"pd-core-iface/1\",\"id\":5,\"method\":\"hedge_for\",\"params\":{\"position\":{\"mint\":7},\"marks\":{},\"now_epoch_s\":\"now\"}}",
        "{\"v\":\"pd-core-iface/1\",\"id\":6,\"method\":\"breaker_state\",\"params\":{\"breaker\":\"nope\",\"now_epoch_s\":0}}",
        "{\"v\":\"pd-core-iface/1\",\"id\":7,\"method\":\"strategy_may_trade\",\"params\":{\"kills\":[],\"strategy_id\":\"x\",\"side\":\"hold\"}}",
    ];
    let mut engine = EngineProc::spawn();
    for line in corpus {
        let reply = engine.ask(line);
        assert_eq!(
            reply["ok"], false,
            "line {line:?} should error, got {reply}"
        );
        assert!(
            reply["error"]["kind"].is_string(),
            "typed error expected: {reply}"
        );
    }
    // Still alive and correct afterwards.
    let reply = engine.ask(&json!({"v": "pd-core-iface/1", "id": 99, "method": "strategy_cap", "params": {"equity_lamports": 10000000000i64, "max_token_numer": 5, "max_token_denom": 100, "strategy_basis_lamports": 0}}).to_string()); // pragma: allowlist secret: strategy_basis_lamports is a lamports amount field name, not a credential
    assert_eq!(reply["ok"], true);
    assert_eq!(reply["result"]["cap_lamports"], 500_000_000);
    drop(engine.stdin);
    let status = engine.child.wait().unwrap();
    assert!(status.success());
}
