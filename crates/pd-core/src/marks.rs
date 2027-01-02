//! Age-carrying marks and the exit path (closes R-1 / R-2).
//!
//! A mark older than 60 s (`mtm_interval_s`) is refused by the exit path,
//! which routes to the explicit `StaleExit` state instead of filling on a
//! stale price (the old desk's `blind_flatten` failure). Every close
//! records `priced: bool` — an unpriced close is never reported as clean.

use crate::budget::MTM_INTERVAL_S;
use rust_decimal::Decimal;
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq)]
pub struct Mark {
    /// Lamports per token base unit, fixed-point.
    pub price: Decimal,
    /// Mark timestamp, epoch seconds (UTC).
    pub ts_epoch_s: i64,
    pub source: String,
}

impl Mark {
    /// Age of this mark at `now_epoch_s`; negative ages (clock skew) are
    /// treated as fresh-but-suspect and returned as-is for the caller.
    pub fn age_s(&self, now_epoch_s: i64) -> i64 {
        now_epoch_s.saturating_sub(self.ts_epoch_s)
    }

    pub fn is_stale(&self, now_epoch_s: i64) -> bool {
        self.age_s(now_epoch_s) > MTM_INTERVAL_S
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct MarkSet {
    pub marks: BTreeMap<String, Mark>,
}

impl MarkSet {
    pub fn get(&self, mint: &str) -> Option<&Mark> {
        self.marks.get(mint)
    }
}

/// The explicit stale-exit state: the exit was refused because the only
/// mark available was too old (or there was no mark at all).
#[derive(Debug, Clone, PartialEq)]
pub struct StaleExit {
    pub mint: String,
    /// Age of the refused mark in seconds; `None` when there was no mark.
    pub mark_age_s: Option<i64>,
    pub reason: String,
}

/// One close, always carrying its priced flag.
#[derive(Debug, Clone, PartialEq)]
pub struct CloseRecord {
    pub mint: String,
    pub priced: bool,
    /// Exit price when priced; `None` for a stale/unpriced close.
    pub price: Option<Decimal>,
    pub proceeds_lamports: Option<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CloseOutcome {
    /// Filled on a fresh mark.
    Priced(CloseRecord),
    /// Refused: explicit stale-exit state, recorded unpriced.
    StaleExit {
        state: StaleExit,
        record: CloseRecord,
    },
}

/// Attempt a close of `mint` at `units` token units against `marks` at
/// `now_epoch_s`. A stale or missing mark never produces a priced fill.
pub fn attempt_close(mint: &str, units: i64, marks: &MarkSet, now_epoch_s: i64) -> CloseOutcome {
    match marks.get(mint) {
        None => CloseOutcome::StaleExit {
            state: StaleExit {
                mint: mint.to_string(),
                mark_age_s: None,
                reason: "no_mark".to_string(),
            },
            record: CloseRecord {
                mint: mint.to_string(),
                priced: false,
                price: None,
                proceeds_lamports: None,
            },
        },
        Some(mark) if mark.is_stale(now_epoch_s) => CloseOutcome::StaleExit {
            state: StaleExit {
                mint: mint.to_string(),
                mark_age_s: Some(mark.age_s(now_epoch_s)),
                reason: "stale_mark".to_string(),
            },
            record: CloseRecord {
                mint: mint.to_string(),
                priced: false,
                price: None,
                proceeds_lamports: None,
            },
        },
        Some(mark) => {
            // proceeds = price (lamports per unit) × units, Decimal-exact,
            // truncated to lamports.
            let proceeds = mark.price * Decimal::from(units);
            let proceeds_lamports: i64 = proceeds.trunc().to_string().parse().unwrap_or(0);
            CloseOutcome::Priced(CloseRecord {
                mint: mint.to_string(),
                priced: true,
                price: Some(mark.price),
                proceeds_lamports: Some(proceeds_lamports),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal_macros::dec;

    fn markset(age: i64, now: i64) -> MarkSet {
        let mut marks = BTreeMap::new();
        marks.insert(
            "M1".to_string(),
            Mark {
                price: dec!(2),
                ts_epoch_s: now - age,
                source: "curve".to_string(),
            },
        );
        MarkSet { marks }
    }

    #[test]
    fn fresh_mark_prices_the_close() {
        let out = attempt_close("M1", 100, &markset(30, 1_000), 1_000);
        match out {
            CloseOutcome::Priced(r) => {
                assert!(r.priced);
                assert_eq!(r.proceeds_lamports, Some(200));
            }
            other => panic!("expected priced, got {other:?}"),
        }
    }

    #[test]
    fn stale_mark_refuses_with_unpriced_record() {
        let out = attempt_close("M1", 100, &markset(61, 1_000), 1_000);
        match out {
            CloseOutcome::StaleExit { state, record } => {
                assert_eq!(state.mark_age_s, Some(61));
                assert!(!record.priced);
            }
            other => panic!("expected stale exit, got {other:?}"),
        }
    }

    #[test]
    fn exactly_sixty_seconds_is_fresh() {
        let out = attempt_close("M1", 100, &markset(60, 1_000), 1_000);
        assert!(matches!(out, CloseOutcome::Priced(_)));
    }
}
