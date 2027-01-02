//! Strategy definitions: the 8 inherited strategy ids, their parameter
//! bounds ported verbatim from `src/pumpgrok/strategies/base.py`
//! (`_STRATEGY_BOUNDS`; `legacy_screening` declares none) and the flow
//! defaults ported verbatim from `src/pumpgrok/strategies/flow.py`
//! (`FLOW_DEFAULTS`).
//!
//! Validation mirrors the Python constructors:
//! - flow strategies (`_WindowStrategy.__init__`) require EXACTLY the
//!   bound key set, each value an integer within its inclusive bounds;
//! - baseline strategies require their single declared parameter
//!   (`breakout_bps` / `max_age_seconds` / `deviation_bps`), an integer
//!   within its inclusive bounds;
//! - `legacy_screening` declares no parameters, so any key is extra.
//!
//! A definition carrying any PRD section 6 safety-register field name, or
//! either PR #192/#196 paper-mode exemption field name, is refused before
//! any other check on values: strategy parameters can never reach for the
//! safety register.

use serde_json::Value;
use std::collections::BTreeMap;

/// The 8 inherited strategy ids (PRD section 4 porting list).
pub const STRATEGY_IDS: [&str; 8] = [
    "legacy_screening",
    "momentum_breakout",
    "new_launch_sniper",
    "mean_reversion",
    "trade_flow_imbalance",
    "buyer_acceleration",
    "combined_flow",
    "bonding_curve_momentum",
];

/// PRD section 6 safety-register field names plus the PR #192/#196
/// exemption field names. No strategy parameter may use any of these.
pub const FORBIDDEN_PARAM_NAMES: [&str; 11] = [
    "max_trade_fraction",
    "max_token_fraction",
    "stop_loss_pct",
    "daily_loss_halt_fraction",
    "drawdown_halt_fraction",
    "max_open_positions",
    "max_trades_per_day",
    "liquidity_floor_multiple",
    "mtm_interval_s",
    concat!("paper_daily_loss", "_halt_fraction"),
    concat!("paper_drawdown", "_halt_fraction"),
];

/// Declared bounds for one strategy id: param -> (inclusive min, max),
/// verbatim from `_STRATEGY_BOUNDS`. `None` for an unknown id; an empty
/// map for `legacy_screening`.
pub fn bounds_for(id: &str) -> Option<BTreeMap<&'static str, (i64, i64)>> {
    let mut m: BTreeMap<&'static str, (i64, i64)> = BTreeMap::new();
    match id {
        "legacy_screening" => {}
        "momentum_breakout" => {
            m.insert("breakout_bps", (0, 10000));
        }
        "new_launch_sniper" => {
            m.insert("max_age_seconds", (0, 86400));
        }
        "mean_reversion" => {
            m.insert("deviation_bps", (0, 10000));
        }
        "trade_flow_imbalance" => {
            m.insert("window_seconds", (2, 600));
            m.insert("imbalance_bps", (1, 10000));
        }
        "buyer_acceleration" => {
            m.insert("window_seconds", (2, 600));
            m.insert("extra_buyers", (1, 10000));
        }
        "bonding_curve_momentum" => {
            m.insert("window_seconds", (2, 600));
            m.insert("progress_bps", (1, 10000));
        }
        "combined_flow" => {
            m.insert("window_seconds", (2, 600));
            m.insert("imbalance_bps", (1, 10000));
            m.insert("extra_buyers", (1, 10000));
            m.insert("progress_bps", (1, 10000));
            m.insert("min_buy_lamports", (1, 100000000000));
            m.insert("min_move_bps", (1, 10000));
        }
        _ => return None,
    }
    Some(m)
}

/// Defaults for one strategy id, verbatim from `FLOW_DEFAULTS` (only the
/// four flow strategies declare defaults). Empty for the baselines and
/// `legacy_screening`; `None` for an unknown id.
pub fn defaults_for(id: &str) -> Option<BTreeMap<&'static str, i64>> {
    let mut m: BTreeMap<&'static str, i64> = BTreeMap::new();
    match id {
        "legacy_screening" | "momentum_breakout" | "new_launch_sniper" | "mean_reversion" => {}
        "trade_flow_imbalance" => {
            m.insert("window_seconds", 30);
            m.insert("imbalance_bps", 3000);
        }
        "buyer_acceleration" => {
            m.insert("window_seconds", 30);
            m.insert("extra_buyers", 2);
        }
        "bonding_curve_momentum" => {
            m.insert("window_seconds", 30);
            m.insert("progress_bps", 50);
        }
        "combined_flow" => {
            m.insert("window_seconds", 30);
            m.insert("imbalance_bps", 3000);
            m.insert("extra_buyers", 2);
            m.insert("progress_bps", 50);
            m.insert("min_buy_lamports", 1000000000);
            m.insert("min_move_bps", 350);
        }
        _ => return None,
    }
    Some(m)
}

/// True for the four `_WindowStrategy` ids (exact key set required).
fn is_flow(id: &str) -> bool {
    matches!(
        id,
        "trade_flow_imbalance" | "buyer_acceleration" | "combined_flow" | "bonding_curve_momentum"
    )
}

/// Extract an integer parameter value the way the Python checks it:
/// `type(value) is int` — JSON booleans, floats (even integral ones) and
/// strings are not integers; integers outside i64 are not integers here.
fn as_int(v: &Value) -> Option<i64> {
    match v {
        Value::Number(n) => n.as_i64(),
        _ => None,
    }
}

/// Validate one strategy definition. On refusal the `Err` string is the
/// recorded reason (it names the rule and the offending parameter).
pub fn validate_definition(id: &str, params: &MapLike) -> Result<(), String> {
    let bounds = bounds_for(id).ok_or_else(|| format!("unknown strategy id: {id}"))?;
    // Safety register / exemption names are refused first, whatever the
    // value: a definition that reaches for them fails before evaluation.
    for key in params.keys() {
        if FORBIDDEN_PARAM_NAMES.contains(&key.as_str()) {
            return Err(format!(
                "forbidden safety parameter: {key} is a PRD section 6 safety-register or PR #192/#196 exemption field; strategy definitions may not carry it"
            ));
        }
    }
    if id == "legacy_screening" {
        if let Some(key) = params.keys().next() {
            return Err(format!(
                "legacy_screening declares no parameters; unexpected parameter: {key}"
            ));
        }
        return Ok(());
    }
    if is_flow(id) {
        // `_WindowStrategy.__init__`: params.keys() != bounds.keys() refuses.
        for key in bounds.keys() {
            if !params.contains_key(*key) {
                return Err(format!(
                    "{id} requires exactly its bound parameters; missing: {key}"
                ));
            }
        }
        for key in params.keys() {
            if !bounds.contains_key(key.as_str()) {
                return Err(format!(
                    "{id} requires exactly its bound parameters; unexpected parameter: {key}"
                ));
            }
        }
    } else {
        // Baseline constructors: the single declared parameter is required.
        for key in bounds.keys() {
            if !params.contains_key(*key) {
                return Err(format!("{id} requires {key}"));
            }
        }
    }
    for (key, (low, high)) in &bounds {
        if let Some(v) = params.get(*key) {
            let n = as_int(v)
                .ok_or_else(|| format!("{id} {key} must be an integer within [{low}, {high}]"))?;
            if n < *low || n > *high {
                return Err(format!(
                    "{id} {key} must be an integer within [{low}, {high}]"
                ));
            }
        }
    }
    Ok(())
}

/// The parameter map shape validation consumes: JSON object fields.
pub type MapLike = serde_json::Map<String, Value>;

/// Convenience wrapper taking a whole JSON object value.
pub fn validate_definition_value(id: &str, params: &Value) -> Result<(), String> {
    let obj = params
        .as_object()
        .ok_or_else(|| "params must be a JSON object".to_string())?;
    validate_definition(id, obj)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn obj(v: Value) -> MapLike {
        v.as_object().unwrap().clone()
    }

    #[test]
    fn bounds_and_defaults_are_verbatim() {
        assert_eq!(bounds_for("legacy_screening"), Some(BTreeMap::new()));
        assert_eq!(bounds_for("nope"), None);
        let cf = bounds_for("combined_flow").unwrap();
        assert_eq!(cf["min_buy_lamports"], (1, 100000000000));
        assert_eq!(cf["window_seconds"], (2, 600));
        let d = defaults_for("combined_flow").unwrap();
        assert_eq!(d["min_buy_lamports"], 1000000000);
        assert_eq!(d["min_move_bps"], 350);
        assert_eq!(
            defaults_for("trade_flow_imbalance").unwrap()["imbalance_bps"],
            3000
        );
    }

    #[test]
    fn accept_at_bound_edges() {
        assert!(validate_definition("momentum_breakout", &obj(json!({"breakout_bps": 0}))).is_ok());
        assert!(
            validate_definition("momentum_breakout", &obj(json!({"breakout_bps": 10000}))).is_ok()
        );
        assert!(
            validate_definition("new_launch_sniper", &obj(json!({"max_age_seconds": 86400})))
                .is_ok()
        );
        assert!(validate_definition(
            "combined_flow",
            &obj(json!({"window_seconds": 2, "imbalance_bps": 1, "extra_buyers": 1, "progress_bps": 1, "min_buy_lamports": 1, "min_move_bps": 1}))
        )
        .is_ok());
        assert!(validate_definition(
            "combined_flow",
            &obj(json!({"window_seconds": 600, "imbalance_bps": 10000, "extra_buyers": 10000, "progress_bps": 10000, "min_buy_lamports": 100000000000i64, "min_move_bps": 10000}))
        )
        .is_ok());
        assert!(validate_definition("legacy_screening", &obj(json!({}))).is_ok());
    }

    #[test]
    fn refusals() {
        // unknown id
        assert!(validate_definition("nope", &obj(json!({}))).is_err());
        // missing required / missing exact-set key
        assert!(validate_definition("momentum_breakout", &obj(json!({}))).is_err());
        assert!(
            validate_definition("trade_flow_imbalance", &obj(json!({"window_seconds": 30})))
                .is_err()
        );
        // extra key on a flow strategy and on legacy
        assert!(validate_definition(
            "trade_flow_imbalance",
            &obj(json!({"window_seconds": 30, "imbalance_bps": 3000, "surprise": 1}))
        )
        .is_err());
        assert!(validate_definition("legacy_screening", &obj(json!({"surprise": 1}))).is_err());
        // non-integer values: float, string, bool
        for bad in [json!(1.5), json!(30.0), json!("30"), json!(true)] {
            assert!(
                validate_definition("momentum_breakout", &obj(json!({"breakout_bps": bad})))
                    .is_err(),
                "value should refuse"
            );
        }
        // out of bounds, both sides
        assert!(
            validate_definition("momentum_breakout", &obj(json!({"breakout_bps": -1}))).is_err()
        );
        assert!(
            validate_definition("momentum_breakout", &obj(json!({"breakout_bps": 10001}))).is_err()
        );
        assert!(
            validate_definition("new_launch_sniper", &obj(json!({"max_age_seconds": 86401})))
                .is_err()
        );
        // huge integer outside i64
        assert!(validate_definition(
            "momentum_breakout",
            &obj(json!({"breakout_bps": 18446744073709551615u64}))
        )
        .is_err());
    }

    #[test]
    fn safety_and_exemption_names_refused_with_reason() {
        for name in FORBIDDEN_PARAM_NAMES {
            let mut p = obj(json!({"breakout_bps": 10}));
            p.insert(name.to_string(), json!(1));
            let err = validate_definition("momentum_breakout", &p).unwrap_err();
            assert!(err.contains(name), "reason should name {name}: {err}");
            assert!(err.contains("forbidden safety parameter"));
        }
    }
}
