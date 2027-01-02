//! Halt evaluation: port of `risk/engine/steps.py` (`evaluate_halts` /
//! `_detect_breach`), in the old code's exact order:
//!
//! 1. kill-switch latch
//! 2. already-latched halt
//! 3. human-cleared-today suppression of re-detection
//! 4. `day_start <= 0` → `Halt(CorruptState)` (fail closed on itself)
//! 5. stale MTM equity → `data_stale` refusal (`risk/limits.py`:
//!    equity for halt checks must come from a MarkToMarket younger than
//!    60 s, else the check itself is refused)
//! 6. daily-loss 5% by INTEGER cross-multiplication
//! 7. drawdown 15% by INTEGER cross-multiplication (the old code floats
//!    drawdown; the port must not — same result, no float money math)
//! 8. open breakers
//!
//! Total function: no panics, no I/O, time is an input.

use crate::money::Money;

#[derive(Debug, Clone, PartialEq)]
pub struct HaltInputs {
    /// Kill-switch latch is engaged (file/env/ledger, folded state).
    pub kill_latched: bool,
    /// A halt is already latched in the folded state.
    pub halt_active: bool,
    pub halt_reason: String,
    /// A human cleared a halt today (UTC day of `now`): re-detection is
    /// suppressed for the rest of the day (`_cleared_today`).
    pub cleared_today: bool,
    pub day_start_equity: Money,
    pub peak_equity: Money,
    /// Age in seconds of the MarkToMarket the equity came from;
    /// `None` means no MTM exists (stale by definition).
    pub mtm_age_s: Option<i64>,
    /// Names of breakers currently open, sorted.
    pub open_breakers: Vec<String>,
    /// Breaker/mark freshness limit (60 s from the register).
    pub mtm_interval_s: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HaltReason {
    KillSwitch,
    AlreadyLatched,
    CorruptState,
    DataStale,
    DailyLoss,
    Drawdown,
    BreakerOpen(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HaltVerdict {
    NoHalt,
    /// Re-detection suppressed by a human clear earlier today.
    SuppressedByClear,
    Halt(HaltReason),
}

/// Evaluate halts for `equity` (lamports) against the folded `inputs`.
pub fn evaluate_halts(inputs: &HaltInputs, equity: Money) -> HaltVerdict {
    if inputs.kill_latched {
        return HaltVerdict::Halt(HaltReason::KillSwitch);
    }
    if inputs.halt_active {
        return HaltVerdict::Halt(HaltReason::AlreadyLatched);
    }
    if inputs.cleared_today {
        return HaltVerdict::SuppressedByClear;
    }
    let day_start = inputs.day_start_equity.lamports();
    if day_start <= 0 {
        return HaltVerdict::Halt(HaltReason::CorruptState);
    }
    match inputs.mtm_age_s {
        None => return HaltVerdict::Halt(HaltReason::DataStale),
        Some(age) if age > inputs.mtm_interval_s => {
            return HaltVerdict::Halt(HaltReason::DataStale);
        }
        _ => {}
    }
    let equity = equity.lamports();
    // Daily loss: (day_start - equity) / day_start >= 5/100, cross-multiplied.
    let loss = day_start as i128 - equity as i128;
    if loss * 100 >= day_start as i128 * 5 {
        return HaltVerdict::Halt(HaltReason::DailyLoss);
    }
    // Drawdown: (peak - equity) / peak >= 15/100, cross-multiplied.
    let peak = inputs.peak_equity.lamports();
    if peak > 0 {
        let dd = peak as i128 - equity as i128;
        if dd * 100 >= peak as i128 * 15 {
            return HaltVerdict::Halt(HaltReason::Drawdown);
        }
    }
    if let Some(name) = inputs.open_breakers.first() {
        return HaltVerdict::Halt(HaltReason::BreakerOpen(name.clone()));
    }
    HaltVerdict::NoHalt
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inputs() -> HaltInputs {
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

    #[test]
    fn window1_daily_loss_point() {
        // Recorded seq 6383: day_start 11,199,334,846, equity 10,602,148,090
        // (loss 597,186,756 = 5.33% >= 5%).
        assert_eq!(
            evaluate_halts(&inputs(), Money(10_602_148_090)),
            HaltVerdict::Halt(HaltReason::DailyLoss)
        );
        // The exact 5% boundary is fractional (day_start * 5 / 100 =
        // 559,966,742.3): a loss of 559,966,742 does not trip, a loss of
        // 559,966,743 does. loss*100 >= day_start*5 decides.
        let no_trip = 11_199_334_846i64 - (11_199_334_846i64 * 5 / 100);
        assert_eq!(
            evaluate_halts(&inputs(), Money(no_trip)),
            HaltVerdict::NoHalt
        );
        assert_eq!(
            evaluate_halts(&inputs(), Money(no_trip - 1)),
            HaltVerdict::Halt(HaltReason::DailyLoss)
        );
    }

    #[test]
    fn window1_drawdown_point() {
        // Recorded seq 11346: day_start 9,984,776,133 (fresh day, daily loss
        // only 0.68%), peak 11,695,959,317, equity 9,917,309,386
        // (drawdown 15.21% >= 15%).
        let inp = HaltInputs {
            day_start_equity: Money(9_984_776_133),
            ..inputs()
        };
        assert_eq!(
            evaluate_halts(&inp, Money(9_917_309_386)),
            HaltVerdict::Halt(HaltReason::Drawdown)
        );
    }

    #[test]
    fn order_kill_then_latched_then_clear_then_corrupt() {
        let mut inp = inputs();
        inp.kill_latched = true;
        inp.halt_active = true;
        assert_eq!(
            evaluate_halts(&inp, Money(1)),
            HaltVerdict::Halt(HaltReason::KillSwitch)
        );
        inp.kill_latched = false;
        assert_eq!(
            evaluate_halts(&inp, Money(1)),
            HaltVerdict::Halt(HaltReason::AlreadyLatched)
        );
        inp.halt_active = false;
        inp.cleared_today = true;
        assert_eq!(
            evaluate_halts(&inp, Money(1)),
            HaltVerdict::SuppressedByClear
        );
        inp.cleared_today = false;
        inp.day_start_equity = Money(0);
        assert_eq!(
            evaluate_halts(&inp, Money(1)),
            HaltVerdict::Halt(HaltReason::CorruptState)
        );
    }

    #[test]
    fn stale_mtm_fails_closed() {
        let mut inp = inputs();
        inp.mtm_age_s = Some(61);
        assert_eq!(
            evaluate_halts(&inp, Money(11_199_334_846)),
            HaltVerdict::Halt(HaltReason::DataStale)
        );
        inp.mtm_age_s = None;
        assert_eq!(
            evaluate_halts(&inp, Money(11_199_334_846)),
            HaltVerdict::Halt(HaltReason::DataStale)
        );
    }
}
